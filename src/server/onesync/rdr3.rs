pub(super) const ORIGIN: [f32; 3] = [0.0, 0.0, -1700.0];
pub(super) const LOCAL_SLOT: u8 = 16;
pub(super) const ANIMAL_TYPE: u8 = 14;
pub(super) const DRAFT_VEHICLE_TYPE: u8 = 15;
pub(super) const PROP_SET_TYPE: u8 = 17;
pub(super) const HERD_TYPE: u8 = 20;
pub(super) const HORSE_TYPE: u8 = 21;
pub(super) const WORLD_PROJECTILE_TYPE: u8 = 23;

pub(super) fn entity_type(wire: u8) -> u8 {
    match wire {
        0 => ANIMAL_TYPE,
        1..=14 => wire - 1,
        _ => wire,
    }
}

pub(super) fn wire_type(entity_type: u8) -> u8 {
    match entity_type {
        ANIMAL_TYPE => 0,
        0..=13 => entity_type + 1,
        _ => entity_type,
    }
}

pub(super) fn is_animal(entity_type: u8) -> bool {
    matches!(entity_type, ANIMAL_TYPE | HORSE_TYPE)
}

#[test]
fn entity_types_survive_the_wire() {
    for wire in 0..32 {
        assert_eq!(wire_type(entity_type(wire)), wire);
    }
    assert_eq!([1, 7, 12, 14].map(entity_type), [0, 6, 11, 13]);
}
