use super::*;

#[test]
fn player_tree_strips_leaf_lengths_and_keeps_sparse_updates() {
    let mut tree =
        SyncTree::new(&PLAYER_TREE, &client_create(), codec::WireFormat::Standard).unwrap();
    let create = tree.encode(CREATE, false).unwrap();
    let mut read_create = BitReader::new(&create);
    assert_eq!(read_create.read(5), Some(0b11001));
    assert!(tree.encode(UPDATE, false).is_none());
    assert!(tree.apply(UPDATE, &client_update(0b10101)).is_some());
    let mut repeated = client_update(0b10101);
    *repeated.last_mut().unwrap() |= 1;
    repeated.push(0x5a);
    assert!(tree.apply(UPDATE, &repeated).is_some());
    assert!(tree.apply(UPDATE, &[0b10110000]).is_none());
    let packet = tree.encode(UPDATE, false).unwrap();
    let mut reader = BitReader::new(&packet);
    assert_eq!(reader.read(1), Some(1));
    assert_eq!(reader.read(20), Some(0b11100000100000000000));
    assert_eq!(reader.read(2), Some(0b11));
    assert_eq!(reader.read(5), Some(0b10101));
    assert!(tree.encode(UPDATE, true).is_none());
}

#[test]
fn decodes_entity_model_and_population_from_clone_leaves() {
    let mut tree = SyncTree::empty(&PED_TREE);
    let mut creation = BitOutput::default();
    creation.write(2, 0);
    creation.write(4, 4);
    creation.write(32, 0xfedc_ba98);
    tree.nodes[0] = Some(NodeData {
        bits: creation.bytes,
        len: creation.offset,
    });
    assert_eq!(tree.model_and_population(6), (0xfedc_ba98, 4));
    tree.nodes[9] = Some(NodeData {
        bits: vec![0x70],
        len: 4,
    });
    assert_eq!(tree.model_and_population(6), (0xfedc_ba98, 7));
    assert_eq!(tree.model_and_population(PLAYER_TYPE), (0, 0));
}

#[test]
fn extended_ids_preserve_ped_armour_damage_source_and_cause() {
    let mut tree = SyncTree {
        format: codec::WireFormat::Extended,
        ..SyncTree::empty(&PED_TREE)
    };
    tree.nodes[12] = Some(ped_health_with_width(Some(200), 100, 8_194, 8_193, 16));
    let health = tree.entity_data(6).health;
    assert_eq!(health.armour, 8_194);
    assert_eq!(health.damage_source, 8_193);
    assert_eq!(health.cause_of_death as u32, 0xbaad_cafe);
}

#[test]
fn reads_extended_sync_tree_lengths_and_embedded_object_ids() {
    let mut creation = BitOutput::default();
    creation.write(16, 5);
    creation.write(5, 0b11001);
    creation.write(12, 0);
    let mut tree =
        SyncTree::new(&PLAYER_TREE, &creation.bytes, codec::WireFormat::Extended).unwrap();
    set_position(&mut tree, 28, 29, 512, true);

    let mut state = BitOutput::default();
    state.write(30, 1);
    state.write(16, 8193);
    state.write(1, 1);
    state.write(5, 1);
    tree.nodes[4] = Some(NodeData {
        bits: state.bytes,
        len: state.offset,
    });
    assert_eq!(tree.player_vehicle(), Some(8193));

    let mut offset = BitOutput::default();
    offset.write(4, 0b1001);
    offset.write(16, 8194);
    offset.write(38, 0);
    offset.write(12, 4095);
    offset.write(12, 0);
    tree.nodes[29] = Some(NodeData {
        bits: offset.bytes,
        len: offset.offset,
    });
    assert_eq!(tree.position(28, 29, true), Some([54.0, 0.0]));
}
