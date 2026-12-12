const MAX_OBJECT_ID: u16 = (1 << 13) - 1;
pub(super) const SERVER_OBJECT_SLOT: u16 = u16::MAX;
const MAX_EXTENDED_OBJECT_ID: u16 = u16::MAX - 1;
pub(crate) const HIGHEST_SLOT: u8 = 128;
pub(super) const RESERVED_SLOT: u8 = 31;

pub(crate) const INITIAL_OBJECT_IDS: usize = 64;
pub(crate) const REQUEST_OBJECT_IDS: usize = 32;

pub(crate) struct ObjectIds {
    owners: Box<[u16]>,
}

impl Default for ObjectIds {
    fn default() -> Self {
        Self::new(false)
    }
}

pub(super) fn max_object_id(extended: bool) -> u16 {
    if extended {
        MAX_EXTENDED_OBJECT_ID
    } else {
        MAX_OBJECT_ID
    }
}

impl ObjectIds {
    pub(super) fn new(extended: bool) -> Self {
        Self {
            owners: vec![0; usize::from(max_object_id(extended)) + 1].into_boxed_slice(),
        }
    }

    pub(super) fn remaining_share(&self, owner: u16, capacity: u16) -> usize {
        let granted = self.owners.iter().filter(|&&id| id == owner).count();
        ((self.owners.len() - 1) / usize::from(capacity)).saturating_sub(granted)
    }

    pub(super) fn grant(
        &mut self,
        owner: u16,
        count: usize,
        is_pending: impl Fn(u16) -> bool,
    ) -> Vec<u8> {
        let mut granted = Vec::new();
        if owner != 0 && owner != u16::MAX {
            granted.reserve(count.min(INITIAL_OBJECT_IDS));
            for (id, current_owner) in self
                .owners
                .iter_mut()
                .enumerate()
                .skip(1)
                .filter(|(id, current_owner)| **current_owner == 0 && !is_pending(*id as u16))
                .take(count.min(INITIAL_OBJECT_IDS))
            {
                *current_owner = owner;
                granted.push(id as u16);
            }
        }
        encode_ranges(&granted)
    }

    pub(super) fn reserve_server(&mut self, pending: impl Fn(u16) -> bool) -> Option<u16> {
        let (id, slot) = self
            .owners
            .iter_mut()
            .enumerate()
            .skip(1)
            .rev()
            .find(|(id, slot)| **slot == 0 && !pending(*id as u16))?;
        *slot = SERVER_OBJECT_SLOT;
        Some(id as u16)
    }

    pub(super) fn release_server(&mut self, id: u16) {
        self.transfer(id, SERVER_OBJECT_SLOT, 0);
    }

    pub(crate) fn owns(&self, owner: u16, id: u16) -> bool {
        owner != 0 && self.owners.get(usize::from(id)) == Some(&owner)
    }

    pub(super) fn reservations(&self) -> impl Iterator<Item = (u16, u16)> + '_ {
        self.owners
            .iter()
            .enumerate()
            .filter_map(|(id, &owner)| (owner != 0).then_some((id as u16, owner)))
    }

    pub(super) fn transfer(&mut self, id: u16, previous: u16, owner: u16) {
        if let Some(slot) = self.owners.get_mut(usize::from(id))
            && *slot == previous
        {
            *slot = owner;
        }
    }

    pub(crate) fn remove_player(&mut self, owner: u16) {
        for current_owner in &mut self.owners {
            if *current_owner == owner {
                *current_owner = 0;
            }
        }
    }
}

fn encode_ranges(mut ids: &[u16]) -> Vec<u8> {
    let mut bytes = vec![0, 0];
    let mut next_origin = 0;
    let mut range_count = 0_u16;

    while let Some(&first) = ids.first() {
        let mut last = first;
        let mut range_end = 1;
        while let Some(&id) = ids.get(range_end).filter(|&&id| id == last + 1) {
            last = id;
            range_end += 1;
        }

        bytes.extend_from_slice(&(first - next_origin - 1).to_le_bytes());
        bytes.extend_from_slice(&(last - first).to_le_bytes());
        next_origin = last + 1;
        range_count += 1;
        ids = &ids[range_end..];
    }

    bytes[..size_of::<u16>()].copy_from_slice(&range_count.to_le_bytes());
    bytes
}

pub(crate) fn slot_id(slot_index: u16, big: bool) -> Option<u16> {
    let highest = if big {
        crate::config::MAX_BIG_CLIENTS
    } else {
        u16::from(HIGHEST_SLOT)
    };
    let slot = highest.checked_sub(slot_index.checked_sub(1)?)?;
    slot.checked_sub(u16::from(slot <= u16::from(RESERVED_SLOT)))
}

pub(crate) fn connect_ok(net_id: u16, slot: u16, server_elapsed_ms: u64) -> Vec<u8> {
    let mut bytes = 1_u32.to_le_bytes().to_vec();
    bytes.extend_from_slice(format!(" {net_id} -1 -1 {slot} {server_elapsed_ms}").as_bytes());
    bytes
}

pub(crate) fn time_sync(request: &[u8], server_elapsed_ms: u32) -> Option<[u8; 12]> {
    let request: &[u8; 8] = request.try_into().ok()?;
    let mut reply = [0; 12];
    reply[..8].copy_from_slice(request);
    reply[8..].copy_from_slice(&server_elapsed_ms.to_le_bytes());
    Some(reply)
}

#[cfg(windows)]
pub(in crate::server) fn clock_millis() -> u64 {
    use std::sync::LazyLock;
    use windows_sys::Win32::System::Performance::{
        QueryPerformanceCounter, QueryPerformanceFrequency,
    };

    static FREQUENCY: LazyLock<u64> = LazyLock::new(|| {
        let mut frequency = 0;
        let result = unsafe { QueryPerformanceFrequency(&mut frequency) };
        assert!(result != 0 && frequency > 0);
        frequency as u64
    });

    let mut counter = 0;
    let result = unsafe { QueryPerformanceCounter(&mut counter) };
    assert!(result != 0 && counter >= 0);
    (u128::from(counter as u64) * 1000 / u128::from(*FREQUENCY)) as u64
}

#[cfg(not(windows))]
pub(in crate::server) fn clock_millis() -> u64 {
    crate::SERVER_START.elapsed().as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocates_disjoint_ranges_and_reuses_released_ids() {
        let mut ids = ObjectIds::default();
        assert_eq!(
            ids.grant(1, INITIAL_OBJECT_IDS, |_| false),
            [1, 0, 0, 0, 63, 0]
        );
        assert_eq!(
            ids.grant(2, INITIAL_OBJECT_IDS, |_| false),
            [1, 0, 64, 0, 63, 0]
        );
        assert_eq!(
            ids.grant(1, REQUEST_OBJECT_IDS, |_| false),
            [1, 0, 128, 0, 31, 0]
        );
        assert!(ids.owns(1, 1));
        assert!(ids.owns(1, 160));
        assert!(ids.owns(2, 128));
        assert!(!ids.owns(2, 129));
        assert!(!ids.owns(1, 0));

        ids.remove_player(1);
        assert!(ids.owns(2, 65));
        assert!(!ids.owns(1, 1));
        assert_eq!(ids.grant(3, 64, |_| false), [1, 0, 0, 0, 63, 0]);
    }

    #[test]
    fn object_grants_skip_pending_removals() {
        let mut ids = ObjectIds::default();
        assert_eq!(ids.grant(2, 2, |id| id == 1), [1, 0, 1, 0, 1, 0]);
        assert_eq!(ids.grant(3, 1, |_| false), [1, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn encodes_fragmented_grants_and_handles_empty_pools() {
        let mut ids = ObjectIds::default();
        ids.grant(1, 2, |_| false);
        ids.grant(2, 2, |_| false);
        ids.remove_player(1);
        assert_eq!(ids.grant(3, 4, |_| false), [2, 0, 0, 0, 1, 0, 1, 0, 1, 0]);
        assert_eq!(ids.grant(0, 4, |_| false), [0, 0]);
        assert_eq!(ids.grant(3, 0, |_| false), [0, 0]);
        ids.owners.fill(4);
        *ids.owners.last_mut().unwrap() = 0;
        assert_eq!(ids.grant(5, 2, |_| false), [1, 0, 254, 31, 0, 0]);
        assert!(ids.owns(5, MAX_OBJECT_ID));
        assert_eq!(ids.grant(6, 1, |_| false), [0, 0]);
    }

    #[test]
    fn encodes_connect_ok_and_time_sync_in_wire_order() {
        assert_eq!(slot_id(1, false), Some(128));
        assert_eq!(slot_id(2, false), Some(127));
        assert_eq!(slot_id(97, false), Some(32));
        assert_eq!(slot_id(98, false), Some(30));
        assert_eq!(slot_id(128, false), Some(0));
        assert_eq!(slot_id(129, false), None);
        assert_eq!(slot_id(0, false), None);
        assert_eq!(slot_id(1, true), Some(2048));
        assert_eq!(slot_id(2018, true), Some(30));
        assert_eq!(slot_id(2048, true), Some(0));
        assert_eq!(slot_id(2049, true), None);
        assert_eq!(
            connect_ok(2, 127, 4_294_967_296),
            b"\x01\x00\x00\x00 2 -1 -1 127 4294967296",
        );
        let request = [1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(
            time_sync(&request, 0x44332211),
            Some([1, 2, 3, 4, 5, 6, 7, 8, 0x11, 0x22, 0x33, 0x44]),
        );
        assert!(time_sync(&request[..7], 0).is_none());
    }
}
