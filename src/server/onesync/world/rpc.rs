use tokio::sync::mpsc;

use crate::server::script_events::{
    BlipOperation, BlipRpc, MAX_BLIP_ENTRIES, MAX_BLIP_TOKEN, ServerEvent,
};

use super::{CloneState, RpcTarget, ScriptWorld};

impl ScriptWorld {
    pub(crate) fn has_rpc_context(&self, handle: i32) -> bool {
        self.rpc_target(handle).is_some()
    }

    pub(crate) fn rpc_entity_argument(&self, handle: i32) -> Option<u32> {
        let world = self.shared();
        if let Some(entity) = world.rpc_entity(handle) {
            return Some(u32::from(entity.object_id));
        }
        let (token, _) = world.rpc_pending_creation(handle)?;
        Some(token | 0x8000_0000)
    }

    pub(in crate::server::onesync) fn rpc_target(&self, handle: i32) -> Option<RpcTarget> {
        let world = self.shared();
        if let Some(entity) = world.rpc_entity(handle) {
            return Some(if entity.owner == 0 {
                RpcTarget::Ownerless
            } else {
                RpcTarget::Peer {
                    owner: entity.owner,
                    context: u32::from(entity.object_id),
                }
            });
        }

        let (token, pending) = world.rpc_pending_creation(handle)?;
        Some(RpcTarget::Peer {
            owner: pending.owner?,
            context: token | 0x8000_0000,
        })
    }

    pub(crate) fn blip_entity_context(&self, handle: i32) -> Option<u32> {
        let world = self.shared();
        if let Some(entity) = world.handles.get(&handle).and_then(|id| world.entity(*id))
            && entity.state != CloneState::Removed
        {
            return Some(u32::from(entity.object_id));
        }
        let (token, _) = world.rpc_pending_creation(handle)?;
        Some(token | 0x8000_0000)
    }

    pub(crate) fn reserve_blip_token(&self) -> Option<u32> {
        let mut world = self.read();
        if world.live_blips.len() >= MAX_BLIP_ENTRIES {
            return None;
        }
        loop {
            world.next_blip_token = world.next_blip_token % MAX_BLIP_TOKEN + 1;
            let token = world.next_blip_token;
            if world.live_blips.insert(token) {
                world.blip_sprites.remove(&token);
                return Some(token);
            }
        }
    }

    pub(crate) fn queue_blip_removal(&self, resource: u32, token: u32) -> bool {
        let mut world = self.read();
        let live = world.live_blips.contains(&token);
        if live {
            world.removed_blips.insert(token, resource);
        }
        live
    }

    pub(crate) fn flush_blip_removals(&self, send: &mpsc::Sender<ServerEvent>) {
        let mut world = self.read();
        while let Some((&token, &resource)) = world.removed_blips.first_key_value() {
            let removal = BlipRpc {
                resource,
                token,
                operation: BlipOperation::Remove,
            };
            if send.try_send(ServerEvent::Blip(removal)).is_err() {
                return;
            }
            world.removed_blips.remove(&token);
            world.live_blips.remove(&token);
            world.blip_sprites.remove(&token);
        }
    }

    pub(crate) fn set_blip_sprite(&self, token: u32, sprite: i32) {
        let mut world = self.read();
        if world.blip_sprites.len() < MAX_BLIP_ENTRIES
            || world.live_blips.contains(&token)
            || world.blip_sprites.contains_key(&token)
        {
            world.blip_sprites.insert(token, sprite);
        }
    }

    pub(crate) fn blip_sprite(&self, token: u32) -> i32 {
        self.shared().blip_sprites.get(&token).copied().unwrap_or(0)
    }
}
