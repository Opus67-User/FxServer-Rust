use serde::Serialize;

use super::BitReader;

pub(super) const REQUEST: &str = "NETWORK_REQUEST_SYNCED_SCENE_EVENT";
pub(super) const START: &str = "NETWORK_START_SYNCED_SCENE_EVENT";
pub(super) const UPDATE: &str = "NETWORK_UPDATE_SYNCED_SCENE_EVENT";
pub(super) const STOP: &str = "NETWORK_STOP_SYNCED_SCENE_EVENT";

pub(super) enum SceneEvent {
    Request(SceneId),
    Start(Box<SceneStart>),
    Update(SceneUpdate),
    Stop(SceneId),
}

impl SceneEvent {
    pub(super) fn read(
        name: &str,
        data: &[u8],
        object_id_bits: usize,
        game_build: u16,
    ) -> Option<Self> {
        let mut bits = BitReader::new(data);
        let scene_id = bits.read(32)? as u32;
        Some(match name {
            REQUEST => Self::Request(SceneId { scene_id }),
            START => Self::Start(Box::new(SceneStart::read(
                scene_id,
                &mut bits,
                object_id_bits,
                game_build,
            )?)),
            UPDATE => Self::Update(SceneUpdate {
                scene_id,
                rate: unsigned_float(&mut bits, 8, 2.0)?,
            }),
            STOP => Self::Stop(SceneId { scene_id }),
            _ => return None,
        })
    }

    pub(super) fn participants(&self) -> Option<impl Iterator<Item = u16> + '_> {
        let Self::Start(scene) = self else {
            return None;
        };
        Some(
            scene
                .ped_entities
                .iter()
                .map(|ped| ped.object_id)
                .chain(scene.non_ped_entities.iter().map(|entity| entity.object_id)),
        )
    }

    pub(super) fn lua_callback(&self, sender: &str) -> (&'static [u8], Vec<u8>) {
        fn arguments(sender: &str, data: impl Serialize) -> Vec<u8> {
            rmp_serde::to_vec_named(&(sender, data)).expect("serializable scene event")
        }

        match self {
            Self::Request(scene) => (b"requestNetworkSyncedSceneEvent", arguments(sender, scene)),
            Self::Start(scene) => (b"startNetworkSyncedSceneEvent", arguments(sender, scene)),
            Self::Update(scene) => (b"updateNetworkSyncedSceneEvent", arguments(sender, scene)),
            Self::Stop(scene) => (b"stopNetworkSyncedSceneEvent", arguments(sender, scene)),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SceneId {
    scene_id: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SceneUpdate {
    scene_id: u32,
    rate: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SceneStart {
    scene_id: u32,
    start_time: u32,
    is_active: bool,
    scene_pos_x: f32,
    scene_pos_y: f32,
    scene_pos_z: f32,
    scene_rot_x: f32,
    scene_rot_y: f32,
    scene_rot_z: f32,
    scene_rot_w: f32,
    has_attach_entity: bool,
    attach_entity_id: u16,
    attach_entity_bone: u8,
    phase_to_stop_scene: f32,
    rate: f32,
    hold_last_frame: bool,
    is_looped: bool,
    phase: f32,
    camera_anim_hash: u32,
    anim_dict_hash: u32,
    ped_entities: Vec<ScenePed>,
    non_ped_entities: Vec<SceneEntity>,
    map_entities: Vec<SceneMapEntity>,
}

impl SceneStart {
    fn read(
        scene_id: u32,
        bits: &mut BitReader<'_>,
        object_id_bits: usize,
        game_build: u16,
    ) -> Option<Self> {
        let start_time = bits.read(32)? as u32;
        let is_active = bits.read(1)? != 0;
        let scene_pos_x = signed_float(bits, 26, 27648.0)?;
        let scene_pos_y = signed_float(bits, 26, 27648.0)?;
        let scene_pos_z = unsigned_float(bits, 26, 4416.0)? - 1700.0;
        let scene_rot_x = signed_float(bits, 30, 1.0)?;
        let scene_rot_y = signed_float(bits, 30, 1.0)?;
        let scene_rot_z = signed_float(bits, 30, 1.0)?;
        let scene_rot_w = signed_float(bits, 30, 1.0)?;
        let has_attach_entity = bits.read(1)? != 0;
        let (attach_entity_id, attach_entity_bone) = if has_attach_entity {
            (bits.read(object_id_bits)? as u16, bits.read(8)? as u8)
        } else {
            (0, 0)
        };
        let phase_to_stop_scene = default_float(bits, 9, 1.0)?;
        let rate = default_float(bits, 8, 2.0)?;
        let hold_last_frame = bits.read(1)? != 0;
        let is_looped = bits.read(1)? != 0;
        let phase = unsigned_float(bits, 9, 1.0)?;
        let camera_anim_hash = if bits.read(1)? != 0 {
            bits.read(32)? as u32
        } else {
            0
        };
        let anim_dict_hash = bits.read(32)? as u32;
        let ped_entities = read_slots(bits, 10, |bits| ScenePed::read(bits, object_id_bits))?;
        let non_ped_slots = if game_build >= 2189 {
            5
        } else if game_build >= 2060 {
            4
        } else {
            3
        };
        let non_ped_entities = read_slots(bits, non_ped_slots, |bits| {
            SceneEntity::read(bits, object_id_bits)
        })?;
        let map_entities = read_slots(bits, usize::from(game_build >= 2060), SceneMapEntity::read)?;
        Some(Self {
            scene_id,
            start_time,
            is_active,
            scene_pos_x,
            scene_pos_y,
            scene_pos_z,
            scene_rot_x,
            scene_rot_y,
            scene_rot_z,
            scene_rot_w,
            has_attach_entity,
            attach_entity_id,
            attach_entity_bone,
            phase_to_stop_scene,
            rate,
            hold_last_frame,
            is_looped,
            phase,
            camera_anim_hash,
            anim_dict_hash,
            ped_entities,
            non_ped_entities,
            map_entities,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ScenePed {
    object_id: u16,
    anim_partial_hash: u32,
    blend_in: f32,
    blend_out: f32,
    mover_blend_in: f32,
    flags: i32,
    ragdoll_blocking_flags: i32,
    ik_flags: u16,
}

impl ScenePed {
    fn read(bits: &mut BitReader<'_>, object_id_bits: usize) -> Option<Self> {
        Some(Self {
            object_id: bits.read(object_id_bits)? as u16,
            anim_partial_hash: bits.read(32)? as u32,
            blend_in: signed_float(bits, 30, 1001.0)?,
            blend_out: signed_float(bits, 30, 1001.0)?,
            mover_blend_in: signed_float(bits, 30, 1001.0)?,
            flags: bits.read(32)? as i32,
            ragdoll_blocking_flags: bits.read(32)? as i32,
            ik_flags: bits.read(15)? as u16,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SceneEntity {
    object_id: u16,
    anim_hash: u32,
    blend_in: f32,
    blend_out: f32,
    flags: i32,
}

impl SceneEntity {
    fn read(bits: &mut BitReader<'_>, object_id_bits: usize) -> Option<Self> {
        Some(Self {
            object_id: bits.read(object_id_bits)? as u16,
            anim_hash: bits.read(32)? as u32,
            blend_in: signed_float(bits, 30, 1001.0)?,
            blend_out: signed_float(bits, 30, 1001.0)?,
            flags: bits.read(32)? as i32,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SceneMapEntity {
    name_hash: u32,
    pos_x: f32,
    pos_y: f32,
    pos_z: f32,
    blend_in: f32,
    blend_out: f32,
    flags: i32,
    anim_hash: u32,
}

impl SceneMapEntity {
    fn read(bits: &mut BitReader<'_>) -> Option<Self> {
        Some(Self {
            name_hash: bits.read(32)? as u32,
            pos_x: signed_float(bits, 19, 27648.0)?,
            pos_y: signed_float(bits, 19, 27648.0)?,
            pos_z: unsigned_float(bits, 19, 4416.0)? - 1700.0,
            blend_in: signed_float(bits, 30, 1001.0)?,
            blend_out: signed_float(bits, 30, 1001.0)?,
            flags: bits.read(32)? as i32,
            anim_hash: bits.read(32)? as u32,
        })
    }
}

fn read_slots<T>(
    bits: &mut BitReader<'_>,
    slots: usize,
    mut read: impl FnMut(&mut BitReader<'_>) -> Option<T>,
) -> Option<Vec<T>> {
    let mut entries = Vec::new();
    for _ in 0..slots {
        if bits.read(1)? != 0 {
            entries.push(read(bits)?);
        }
    }
    Some(entries)
}

fn unsigned_float(bits: &mut BitReader<'_>, width: usize, scale: f32) -> Option<f32> {
    let value = bits.read(width)? as f32;
    Some((value / ((1_u32 << width) - 1) as f32) * scale)
}

fn signed_float(bits: &mut BitReader<'_>, width: usize, scale: f32) -> Option<f32> {
    let negative = bits.read(1)? != 0;
    let value = unsigned_float(bits, width - 1, scale)?;
    Some(if negative && value != 0.0 {
        -value
    } else {
        value
    })
}

fn default_float(bits: &mut BitReader<'_>, width: usize, scale: f32) -> Option<f32> {
    if bits.read(1)? != 0 {
        Some(1.0)
    } else {
        unsigned_float(bits, width, scale)
    }
}
