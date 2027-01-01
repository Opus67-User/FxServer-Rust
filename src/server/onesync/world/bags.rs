use crate::server::onesync::state_bags::ingress::StateBagPacket;

use super::{
    BagId, Bags, ClientStateBagWrite, CloneState, Entity, MAX_PENDING_CLIENT_BAG_WRITES,
    MAX_PENDING_EVENTS, ScriptWorld, SentBags, WorldEvent,
};

impl ScriptWorld {
    pub(in crate::server::onesync) fn reap_state_bags<'a>(
        &self,
        recipients: impl Iterator<Item = &'a SentBags>,
    ) {
        self.read().bags.reap_deletions(recipients);
    }

    pub(crate) fn state_bag_value(&self, name: &[u8], key: &[u8]) -> Option<Vec<u8>> {
        let id = BagId::parse(name)?;
        self.shared()
            .script_bags(id)
            .get(id, key)
            .map(<[u8]>::to_vec)
    }

    pub(crate) fn state_bag_keys(&self, name: &[u8]) -> Vec<Vec<u8>> {
        BagId::parse(name).map_or_else(Vec::new, |id| self.shared().script_bags(id).keys(id))
    }

    pub(crate) fn entity_from_state_bag_name(&self, name: &[u8]) -> Option<Entity> {
        let id = crate::config::console_decimal(name.strip_prefix(b"entity:")?)?;
        let id = u16::try_from(id).ok()?;
        let world = self.shared();
        world
            .removing_bag(BagId::Entity(id))
            .map(|removed| removed.entity)
            .or_else(|| {
                world
                    .entity(id)
                    .filter(|entity| entity.state != CloneState::Removed)
                    .copied()
            })
    }

    pub(crate) fn can_set_state_bag(&self, name: &[u8], key: &[u8], value: &[u8]) -> bool {
        Bags::valid_write(key, value)
            && BagId::parse(name).is_some_and(|id| self.shared().has_bag(id))
    }

    pub(crate) fn set_state_bag(
        &self,
        name: &[u8],
        key: &[u8],
        value: &[u8],
        replicated: bool,
    ) -> bool {
        let Some(id) = BagId::parse(name) else {
            return false;
        };
        let mut world = self.read();
        world.has_bag(id) && world.bags.set(id, key, value, replicated)
    }

    pub(in crate::server::onesync) fn queue_client_state_bag_write(
        &self,
        player: u16,
        slot: u16,
        packet: StateBagPacket<'_>,
    ) {
        if !Bags::valid_write(packet.key, packet.value) {
            return;
        }
        let Some(bag) = BagId::parse(packet.name) else {
            return;
        };
        let mut world = self.read();
        let Some(stamp) = world.client_bag_stamp(player, bag) else {
            return;
        };
        if world.events.len() >= MAX_PENDING_EVENTS
            || world.pending_client_bag_writes >= MAX_PENDING_CLIENT_BAG_WRITES
        {
            return;
        }
        let name = bag.name();
        if name.as_bytes() != packet.name {
            return;
        }
        world.pending_client_bag_writes += 1;
        world
            .events
            .push_back(WorldEvent::StateBagWrite(ClientStateBagWrite {
                player,
                bag,
                stamp,
                slot,
                name,
                key: packet.key.to_vec(),
                value: packet.value.to_vec(),
            }));
        self.0.changed.notify_one();
    }

    pub(crate) fn can_apply_client_state_bag_write(&self, update: &ClientStateBagWrite) -> bool {
        self.shared().client_bag_stamp(update.player, update.bag) == Some(update.stamp)
    }

    pub(crate) fn apply_client_state_bag_write(&self, update: &ClientStateBagWrite) -> bool {
        let mut world = self.read();
        world.client_bag_stamp(update.player, update.bag) == Some(update.stamp)
            && world.bags.set(update.bag, &update.key, &update.value, true)
    }
}
