use std::{borrow::Cow, collections::BTreeMap, sync::OnceLock};

use super::super::population::sector_coordinate;
use super::scope::Sight;
use super::{
    Entity, Player, Recipient, Replication, STREAM_IN_DISTANCE, ScriptWorld, StreamScope, UPDATE,
    World,
};

type Cell = (u8, u8);
const SECTORS: u8 = 3;
const _: () = assert!(STREAM_IN_DISTANCE < SECTORS as f32 * 150.0);

struct FrameEntity {
    position: Option<[f32; 3]>,
    sight: OnceLock<Option<Sight>>,
    delta: OnceLock<(u64, Option<Vec<u8>>)>,
    creation: OnceLock<[Option<Vec<u8>>; 2]>,
}

pub(in crate::server) struct SpatialIndex {
    cells: BTreeMap<Cell, Vec<u16>>,
    global: Vec<u16>,
    slots: Vec<u16>,
    entities: Vec<FrameEntity>,
    selective: bool,
    radius_revision: u64,
}

fn cell([x, y, _]: [f32; 3]) -> Cell {
    (
        sector_coordinate(x) as u8 / SECTORS,
        sector_coordinate(y) as u8 / SECTORS,
    )
}

impl Replication {
    pub(in crate::server::onesync) fn spatial_index(&self) -> Option<SpatialIndex> {
        let selective = self.big && self.settings.distance_culling && self.entities.len() >= 128;
        if !selective && self.players.len() < 2 {
            return None;
        }
        let world = self.script_world.as_ref().map(ScriptWorld::shared);
        let mut index = SpatialIndex {
            cells: BTreeMap::new(),
            global: Vec::new(),
            entities: Vec::with_capacity(self.entities.len()),
            slots: vec![0; usize::from(*self.entities.last_key_value()?.0) + 1],
            selective,
            radius_revision: world.as_ref().map_or(0, |world| world.radius_revision),
        };
        let mut states = world.as_deref().map(World::entities_in_order);
        for (&id, entity) in &self.entities {
            let position = entity.stream_position(&self.entities, self.settings.fog_of_war);
            index.slots[usize::from(id)] = index.entities.len() as u16;
            index.entities.push(FrameEntity {
                position,
                sight: OnceLock::new(),
                delta: OnceLock::new(),
                creation: OnceLock::new(),
            });
            if !selective {
                continue;
            }
            let state = states.as_mut().and_then(|states| states(id));
            if let Some(pos) = position
                && pos.iter().all(|n| n.is_finite())
                && !state.is_some_and(|state| state.scope().1.is_some())
            {
                index.cells.entry(cell(pos)).or_default().push(id);
            } else {
                index.global.push(id);
            }
        }
        Some(index)
    }
}

impl SpatialIndex {
    fn entity(&self, id: u16) -> &FrameEntity {
        &self.entities[usize::from(self.slots[usize::from(id)])]
    }

    pub(super) fn position(&self, id: u16) -> Option<[f32; 3]> {
        self.entity(id).position
    }

    pub(super) fn sight(&self, id: u16) -> &OnceLock<Option<Sight>> {
        &self.entity(id).sight
    }

    pub(super) fn delta(&self, id: u16, entity: &Entity, selected: u64) -> Option<Cow<'_, [u8]>> {
        let encode = || entity.tree.encode_nodes(UPDATE, false, selected);
        let (mask, payload) = self.entity(id).delta.get_or_init(|| (selected, encode()));
        if *mask == selected {
            payload.as_deref().map(Cow::Borrowed)
        } else {
            encode().map(Cow::Owned)
        }
    }

    pub(super) fn creation(&self, id: u16, entity: &Entity) -> [Option<Cow<'_, [u8]>>; 2] {
        self.entity(id)
            .creation
            .get_or_init(|| entity.tree.encode_creation())
            .each_ref()
            .map(|payload| payload.as_deref().map(Cow::Borrowed))
    }

    pub(super) fn select(
        &self,
        scope: &StreamScope<'_>,
        recipient: &Recipient,
        player: &Player,
    ) -> Option<Vec<u16>> {
        if !self.selective {
            return None;
        }
        if let Some(world) = scope.world {
            if world.radius_revision != self.radius_revision {
                return None;
            }
            if recipient.custom_radius {
                let object = player.entity_id?;
                if world.custom_entity_radius(object)
                    || world.culling_radius_squared(recipient.id, object)?
                        > STREAM_IN_DISTANCE.powi(2)
                {
                    return None;
                }
            }
        }
        let mut cells = Vec::with_capacity(18);
        for focus in [recipient.focus, recipient.camera_position]
            .into_iter()
            .flatten()
        {
            if !focus.iter().all(|n| n.is_finite()) {
                return None;
            }
            let (x, y) = cell(focus);
            for i in x.saturating_sub(1)..=x + 1 {
                for j in y.saturating_sub(1)..=y + 1 {
                    cells.push((i, j));
                }
            }
        }
        if cells.is_empty() {
            return None;
        }
        if let Some(population) = scope.population {
            cells.extend(
                population
                    .owned_tiles(recipient.id, recipient.bucket)
                    .map(|(x, y)| (x / SECTORS, y / SECTORS)),
            );
        }
        cells.sort_unstable();
        cells.dedup();
        let mut marks = vec![0_u64; self.entities.len().div_ceil(64)];
        let nearby = cells.iter().filter_map(|key| self.cells.get(key)).flatten();
        for &id in self
            .global
            .iter()
            .chain(player.visible.keys())
            .chain(&player.owned)
            .chain(nearby)
        {
            if let Some(&slot) = self.slots.get(usize::from(id)) {
                marks[usize::from(slot) / 64] |= 1 << (slot % 64);
            }
        }
        let mut slots =
            Vec::with_capacity(marks.iter().map(|word| word.count_ones() as usize).sum());
        for (index, mut word) in marks.into_iter().enumerate() {
            while word != 0 {
                slots.push((index * 64) as u16 + word.trailing_zeros() as u16);
                word &= word - 1;
            }
        }
        Some(slots)
    }
}

#[cfg(test)]
#[path = "spatial_radius_tests.rs"]
mod radius_tests;
