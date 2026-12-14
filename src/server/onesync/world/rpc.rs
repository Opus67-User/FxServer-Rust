use crate::server::script_events::MAX_BLIP_ENTRIES;

use super::{CloneState, RpcTarget, ScriptWorld};

impl ScriptWorld {
    pub(crate) fn has_rpc_context(&self, handle: i32) -> bool {
        self.rpc_target(handle).is_some()
    }

    pub(crate) fn rpc_entity_argument(&self, handle: i32) -> Option<u32> {
        let world = self.read();
        if let Some(entity) = world.rpc_entity(handle) {
            return Some(u32::from(entity.object_id));
        }
        let (token, _) = world.rpc_pending_creation(handle)?;
        Some(token | 0x8000_0000)
    }

    pub(in crate::server::onesync) fn rpc_target(&self, handle: i32) -> Option<RpcTarget> {
        let world = self.read();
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
        let world = self.read();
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
        if world.next_blip_token == MAX_BLIP_ENTRIES {
            return None;
        }
        world.next_blip_token += 1;
        Some(world.next_blip_token as u32)
    }

    pub(crate) fn set_blip_sprite(&self, token: u32, sprite: i32) {
        let mut world = self.read();
        if world.blip_sprites.len() < MAX_BLIP_ENTRIES
            || (1..=MAX_BLIP_ENTRIES as u32).contains(&token)
            || world.blip_sprites.contains_key(&token)
        {
            world.blip_sprites.insert(token, sprite);
        }
    }

    pub(crate) fn blip_sprite(&self, token: u32) -> i32 {
        self.read().blip_sprites.get(&token).copied().unwrap_or(0)
    }
}
