use super::{Replication, rage_hash};

impl Replication {
    pub(in crate::server::onesync) fn handle_ack(&mut self, net_id: u16, raw: &[u8]) -> bool {
        let Some(player) = self.players.get_mut(&net_id) else {
            return false;
        };
        let Some(history) = &mut player.arq_frames else {
            return false;
        };
        let Some((frame, ignored, recreate)) = read_ack(raw) else {
            return false;
        };
        let Some(objects) = history.remove(&frame) else {
            return false;
        };
        for sent in objects {
            let Some(known) = player.visible.get_mut(&sent.object_id) else {
                continue;
            };
            if sent.uniqifier != known.uniqifier
                || known.sent_frame == 0
                || frame <= known.last_response.into()
                || known
                    .create_frame
                    .is_none_or(|created| frame <= created.into())
            {
                continue;
            }
            if recreate.contains(&sent.object_id) {
                known.create_frame = None;
                known.reset_delivery();
            } else if ignored.contains(&sent.object_id) {
                known.reset_delivery();
            } else {
                known.owner_notice = false;
                known.last_response = frame as u32;
                known.acknowledged_revision = Some(sent.revision as u32);
            }
        }
        true
    }

    pub(in crate::server::onesync) fn handle_nak(&mut self, net_id: u16, raw: &[u8]) -> bool {
        if self.settings.arq {
            return false;
        }
        let Some(player) = self.players.get_mut(&net_id) else {
            return false;
        };
        let Some(nak) = read_nak(raw) else {
            return false;
        };
        if nak.frame > player.server_frame {
            return false;
        }

        for (object_id, known) in player.visible.iter_mut() {
            let sent_frame = u64::from(known.sent_frame);
            let lost_create = known.create_frame.map(u64::from).is_some_and(|created| {
                (nak.recreate.contains(&object_id) && created <= nak.frame)
                    || nak
                        .missing
                        .is_some_and(|(first, last)| (first..=last).contains(&created))
            });
            if lost_create
                || (sent_frame <= nak.frame && nak.ignore.contains(&object_id))
                || nak.missing.is_some_and(|(first, last)| {
                    first <= sent_frame && last >= known.base_frame.into()
                })
            {
                if lost_create {
                    known.create_frame = None;
                }
                known.owner_notice = self
                    .entities
                    .get(&object_id)
                    .is_some_and(|entity| entity.owner == net_id);
                known.sent_frame = 0;
            }
        }
        if let Some((first, last)) = nak.missing {
            player.last_loss = Some(player.server_frame);
            for pending in player.pending_removals.values_mut() {
                if pending
                    .recent_sends
                    .iter()
                    .any(|sent| *sent != 0 && (first..=last).contains(sent))
                {
                    pending.retry_now = true;
                }
            }
        }
        true
    }
}

struct Nak {
    frame: u64,
    missing: Option<(u64, u64)>,
    ignore: Vec<u16>,
    recreate: Vec<u16>,
}

fn read_ack(raw: &[u8]) -> Option<(u64, Vec<u16>, Vec<u16>)> {
    let (kind, body) = raw.split_first_chunk::<4>()?;
    if u32::from_le_bytes(*kind) != rage_hash(b"gameStateAck".iter().copied()) {
        return None;
    }
    let (frame, rest) = read_u64(body)?;
    let (ignored, rest) = read_report_ids(rest, 10)?;
    let (recreate, rest) = read_report_ids(rest, 2)?;
    rest.is_empty().then_some((frame, ignored, recreate))
}

fn read_nak(raw: &[u8]) -> Option<Nak> {
    let (kind, body) = raw.split_first_chunk::<4>()?;
    if u32::from_le_bytes(*kind) != rage_hash(b"gameStateNAck".iter().copied()) {
        return None;
    }
    let (&flags, rest) = body.split_first()?;
    if flags & !0xf != 0 || flags & 8 == 0 {
        return None;
    }
    let (frame, mut rest) = read_u64(rest)?;
    let mut missing = None;
    if flags & 1 != 0 {
        let (first, next) = read_u64(rest)?;
        let (last, next) = read_u64(next)?;
        if first > last || last > frame {
            return None;
        }
        missing = Some((first, last));
        rest = next;
    }
    let mut ignore = Vec::new();
    if flags & 2 != 0 {
        (ignore, rest) = read_report_ids(rest, 10)?;
    }
    let mut recreate = Vec::new();
    if flags & 4 != 0 {
        (recreate, rest) = read_report_ids(rest, 2)?;
    }
    rest.is_empty().then_some(Nak {
        frame,
        missing,
        ignore,
        recreate,
    })
}

fn read_u64(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let (value, rest) = bytes.split_first_chunk()?;
    Some((u64::from_le_bytes(*value), rest))
}

fn read_report_ids(raw: &[u8], width: usize) -> Option<(Vec<u16>, &[u8])> {
    let (&count, body) = raw.split_first()?;
    let (items, rest) = body.split_at_checked(usize::from(count) * width)?;
    let ids = items
        .chunks_exact(width)
        .map(|item| u16::from_le_bytes([item[0], item[1]]))
        .collect();
    Some((ids, rest))
}
