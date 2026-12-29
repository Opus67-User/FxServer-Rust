use super::super::{OBJECT_TREE, PICKUP_TREE};
use super::*;

fn node(fields: &[(usize, usize)]) -> Option<NodeData> {
    let mut bits = BitOutput::default();
    for &(width, value) in fields {
        bits.write(width, value);
    }
    Some(NodeData {
        bits: bits.bytes,
        len: bits.offset,
    })
}

fn assert_close(actual: [f32; 3], expected: [f32; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 0.1, "{actual} {expected}");
    }
}

#[test]
fn objects_and_pickups_report_their_rotation_and_speed() {
    let quarter_turn = [(2, 3), (11, 1023), (11, 1023), (11, 2047)];
    let sign = 1 << 11;
    for (kind, schema) in [(5, &OBJECT_TREE), (7, &PICKUP_TREE)] {
        let mut tree = SyncTree::empty(schema);
        let low_resolution = [(1, 0)].into_iter().filter(|_| kind == 5);
        let rotation: Vec<_> = low_resolution.chain(quarter_turn).collect();
        tree.nodes[18] = node(&rotation);
        tree.nodes[19] = node(&[(12, 16), (12, sign | 32), (12, 0)]);
        tree.nodes[20] = node(&[(10, 32), (10, 512 | 64), (10, 0)]);
        let data = tree.entity_data(kind);
        assert_close(data.rotation, [0.0, 0.0, 90.0]);
        assert_eq!(data.velocity, [1.0, -2.0, 0.0]);
        assert_eq!(data.angular_velocity, [1.0, -2.0, 0.0]);
    }

    let mut tree = SyncTree::empty(&OBJECT_TREE);
    let negative = 1 << 19;
    let eighth = ((1 << 19) - 1) / 8;
    tree.nodes[18] = node(&[(1, 1), (20, 0), (20, negative | eighth), (20, eighth / 2)]);
    assert_close(tree.entity_data(5).rotation, [0.0, -90.0, 45.0]);
}

#[test]
fn pickup_attachment_is_read_from_its_own_field() {
    let mut tree = SyncTree::empty(&PICKUP_TREE);
    tree.nodes[15] = node(&[(1, 1), (13, 42)]);
    assert_eq!(tree.entity_data(7).flags.attachment_target, Some(42));
    tree.nodes[15] = node(&[(1, 0)]);
    assert_eq!(tree.entity_data(7).flags.attachment_target, None);
}

#[test]
fn map_objects_and_parachutes_are_recognized() {
    let map_object = |owner, fragments, exploded, exploding, known| {
        let mut tree = SyncTree::empty(&OBJECT_TREE);
        let mut fields = vec![
            (5, owner),
            (31, 1),
            (31, 2),
            (31, 3),
            (1, 0),
            (1, fragments),
        ];
        fields.extend([(2, 0), (1, exploded), (1, exploding), (1, 0)]);
        fields.extend((fragments == 1).then_some((5, 31)));
        fields.push((1, known));
        tree.nodes[0] = node(&fields);
        tree.origin(5).map_object_destroyed
    };
    for owner in [0, 2] {
        assert_eq!(map_object(owner, 0, 0, 0, 1), Some(false));
        assert_eq!(map_object(owner, 0, 1, 0, 1), Some(false));
        assert_eq!(map_object(owner, 1, 1, 0, 1), Some(true));
        assert_eq!(map_object(owner, 0, 0, 1, 1), Some(true));
        assert_eq!(map_object(owner, 1, 1, 1, 0), Some(false));
    }
    assert_eq!(map_object(4, 1, 1, 1, 1), None);
    let mut truncated = SyncTree::empty(&OBJECT_TREE);
    truncated.nodes[0] = node(&[(5, 0), (31, 1)]);
    assert_eq!(truncated.origin(5).map_object_destroyed, Some(false));

    let attached = |task, options: [usize; 4], flags| {
        let mut tree = SyncTree::empty(&OBJECT_TREE);
        tree.nodes[5] = node(&[(1, task)]);
        let mut fields = vec![(1, 1), (13, 42)];
        for (present, width) in options.into_iter().zip([45, 64, 45, 16]) {
            fields.push((1, present));
            fields.extend(std::iter::repeat_n((1, 1), present * width));
        }
        fields.push((19, flags));
        tree.nodes[10] = node(&fields);
        tree.origin(5).parachute_owner
    };
    assert_eq!(attached(1, [0; 4], 130), Some(42));
    assert_eq!(attached(1, [1; 4], 130 | 1), Some(42));
    assert_eq!(attached(1, [1, 0, 1, 0], 128), None);
    assert_eq!(attached(0, [0; 4], 130), None);
}
