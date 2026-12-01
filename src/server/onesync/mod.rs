mod codec;
pub(super) mod control;
mod replication;

use std::path::Path;

use anyhow::Result;

use self::{codec::Dictionary, control::ObjectIds, replication::Replication};

pub(super) struct OneSync {
    dictionary: Dictionary,
    objects: ObjectIds,
    replication: Replication,
}

impl OneSync {
    pub(super) fn new(dictionary_path: &Path) -> Result<Self> {
        let mut replication = Replication::default();
        replication.set_trace(
            std::env::var("FXSERVER_RUST_LOG_TRANSPORT").is_ok_and(|value| value == "1"),
        );
        Ok(Self {
            dictionary: Dictionary::load(dictionary_path)?,
            objects: ObjectIds::default(),
            replication,
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test() -> Self {
        Self {
            dictionary: Dictionary::for_test(),
            objects: ObjectIds::default(),
            replication: Replication::default(),
        }
    }

    pub(super) fn add_peer(&mut self, player: u16) {
        self.replication.add_peer(player);
    }

    pub(super) fn remove_peer(&mut self, player: u16) {
        self.replication.remove_peer(player);
        self.objects.remove_player(player);
    }

    pub(super) fn grant(&mut self, player: u16, count: usize) -> Vec<u8> {
        self.objects.grant(player, count)
    }

    pub(super) fn route(&mut self, player: u16, payload: &[u8]) -> Option<Vec<u8>> {
        let packet = codec::decode_client(payload, false, &self.dictionary)?;
        let batch = self
            .replication
            .handle(player, packet, |id| self.objects.owns(player, id))?;
        codec::encode_acks(batch.frame, &batch.acks, false)
    }

    pub(super) fn nack(&mut self, player: u16, packet: &[u8]) {
        self.replication.handle_nak(player, packet);
    }

    pub(super) fn frame(&mut self, player: u16, now_millis: u64) -> Option<Vec<u8>> {
        self.replication.frame(player, now_millis)
    }
}
