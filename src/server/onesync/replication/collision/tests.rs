use super::super::{Replication, ReplicationSettings};
use super::*;
use std::fs;
use tempfile::TempDir;

pub(super) fn fixture(count: usize, mut triangle: impl FnMut(usize) -> (u8, Triangle)) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut buffer = b"FXLOS001".to_vec();
    buffer.extend((count as u32).to_le_bytes());
    for i in 0..count {
        let (material, vertices) = triangle(i);
        buffer.extend([material, 0, 0, 0]);
        for v in vertices.into_iter().flatten() {
            buffer.extend(v.to_le_bytes());
        }
    }
    fs::write(dir.path().join("fog-of-war.bin"), buffer).unwrap();
    dir
}

pub(super) fn compact(dir: &TempDir) -> TempDir {
    let out = tempfile::tempdir().unwrap();
    pack_fog_of_war(
        &dir.path().join("fog-of-war.bin"),
        &out.path().join("fog-of-war.bin"),
    )
    .unwrap();
    out
}

fn coordinates(dir: &TempDir) -> Vec<[[u32; 3]; 3]> {
    let (mut source, blocks) = Storage::open(dir.path()).unwrap();
    let mut bits = Vec::new();
    for block in &blocks {
        source.read(block).unwrap();
        bits.extend(
            source
                .triangles
                .iter()
                .map(|t| t.map(|p| p.map(f32::to_bits))),
        );
    }
    bits.sort_unstable();
    bits
}

#[test]
fn packed_pages_keep_exact_opaque_vertices_including_the_partial_tail() {
    let dir = fixture(5189, |i| {
        let x = i as f32 * -0.139;
        let material = if i % 13 == 0 { 113 } else { 1 };
        (material, [[x, -0., 0.1], [x, 1.5, 0.], [x, 1.5, 5123.251]])
    });
    let packed = compact(&dir);
    let expected = coordinates(&dir);
    assert_eq!(expected.len(), 4789);
    assert_eq!(coordinates(&packed), expected);
    let clear = fixture(300, |_| (113, [[0.; 3]; 3]));
    for root in [&clear, &compact(&clear)] {
        let map = CollisionMap::load(root.path()).unwrap();
        assert!(map.visible([0.; 3], [10.; 3]));
        assert_eq!((pages(&map).len(), answers(&map)), (0, 0));
    }
}

fn pages(map: &CollisionMap) -> Vec<usize> {
    let pages = &map.geometry.pages;
    let loaded = locked(&pages.loader).loaded.clone();
    assert!(loaded.iter().all(|&key| pages.slots[key].get().is_some()));
    let filled = pages.slots.iter().filter(|page| page.get().is_some());
    assert_eq!(filled.count(), loaded.len());
    loaded
}

fn answers(map: &CollisionMap) -> usize {
    let answers = map.geometry.answers.iter();
    answers.map(|answers| locked(answers).len()).sum()
}

fn wall(i: usize) -> (u8, Triangle) {
    let x = (i / 2) as f32 * 2.0;
    let a = [x, -2., -2.];
    let b = [x, 2., -2.];
    let c = [x, 2., 2.];
    let d = [x, -2., 2.];
    (
        1,
        if i.is_multiple_of(2) {
            [a, b, c]
        } else {
            [c, d, a]
        },
    )
}

#[test]
fn parallel_rays_include_both_faces_and_exclude_the_adjacent_gap() {
    let bounds = Bounds::around([wall(0).1, wall(1).1].as_flattened());
    let tree = Tree::index(&mut [bounds], |bounds| *bounds);
    let intersects = |ray| tree.find(ray, Some).is_some();
    for sign in [0., -0.] {
        for y in [-2., 2., 0.] {
            assert!(intersects(Ray::new([-2., y, 0.], [4., sign, 0.])));
        }
        for y in [-2.01, 2.01] {
            assert!(!intersects(Ray::new([-2., y, 0.], [4., sign, 0.])));
        }
    }
}

#[test]
fn eviction_and_small_movements_cannot_reuse_a_stale_visibility_answer() {
    let dir = fixture(8192, wall);
    for (root, packs) in [(&dir, 32), (&compact(&dir), 64)] {
        let mut map = CollisionMap::load(root.path()).unwrap();
        map.change(|geometry| {
            geometry.pages.capacity = 2 * packs;
            geometry.pages.limit = 4 * packs;
        });
        for i in (0..4096).step_by(127).chain([0, 127, 4095]) {
            let x = i as f32 * 2.;
            let observer = [x - 0.25, 0., 0.];
            assert!(!map.visible(observer, [x + 0.01, 0., 0.]));
            assert!(map.visible(observer, [x - 0.01, 0., 0.]));
            assert!(!map.visible([x + 0.01, 0., 0.], observer));
            assert!(map.visible([x, 3., 0.], [x, 4., 0.]));
            assert!(pages(&map).len() <= 4);
            map.trim();
            assert!(pages(&map).len() <= 2);
        }
        assert_eq!(pages(&map).len(), 2);
        map.clear_cache();
        assert!(!map.visible([-1., 0., 0.], [1., 0., 0.]));
    }
}

#[test]
fn idle_and_disabled_servers_release_geometry_and_answers() {
    let dir = fixture(2, wall);
    let mut sync = Replication {
        collision: Some(CollisionMap::load(dir.path()).unwrap()),
        ..Replication::default()
    };
    let enabled = ReplicationSettings {
        fog_of_war: true,
        ..Default::default()
    };
    sync.add_peer(1);
    sync.add_peer(2);
    for disable in [true, false] {
        sync.update_settings(enabled);
        let map = sync.collision.as_ref().unwrap();
        for i in 0..=MAX_ANSWERS {
            assert!(!map.visible([-1., 0., 0.], [1. + i as f32, 0., 0.]));
        }
        assert_eq!(pages(map).len(), 1);
        assert!((1..=MAX_ANSWERS).contains(&answers(map)));
        if disable {
            sync.update_settings(ReplicationSettings::default());
        } else {
            sync.remove_peer(2);
        }
        let map = sync.collision.as_ref().unwrap();
        assert_eq!((pages(map).len(), answers(map)), (0, 0));
        let scratch = map.scratch.borrow();
        assert_eq!(scratch.hints.capacity(), 0);
        let ray = Ray::new([-1., 0., 0.65], [2., 0., 0.]);
        assert!(scratch.recent.blocker(ray).is_none());
    }
}

#[test]
fn failed_conversion_and_corrupt_packed_files_do_not_publish_partial_geometry() {
    let dir = fixture(1027, wall);
    let packed = compact(&dir);
    let raw = dir.path().join("fog-of-war.bin");
    let file = packed.path().join("fog-of-war.bin");
    let mut bytes = fs::read(&file).unwrap();
    assert!(pack_fog_of_war(&raw, &file).is_err());
    assert_eq!(fs::read(&file).unwrap(), bytes);
    let invalid = dir.path().join("output.bin");
    let repacked = tempfile::tempdir().unwrap();
    pack_fog_of_war(&file, &repacked.path().join("fog-of-war.bin")).unwrap();
    let map = CollisionMap::load(repacked.path()).unwrap();
    for i in 0..513 {
        let x = i as f32 * 2.;
        assert!(!map.visible([x - 0.25, 0., 0.], [x + 0.25, 0., 0.]));
        assert!(map.visible([x + 0.25, 0., 0.], [x + 1.75, 0., 0.]));
    }
    fs::write(&raw, b"FXLOS001\x01\0\0\0").unwrap();
    assert!(pack_fog_of_war(&raw, &invalid).is_err());
    assert!(!invalid.exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    for offset in [0, 8, 12, 16, 20, 44, 55, bytes.len() - 1] {
        bytes[offset] ^= 0x80;
        fs::write(&file, &bytes).unwrap();
        assert!(CollisionMap::load(packed.path()).is_err());
        bytes[offset] ^= 0x80;
    }
    fs::write(&file, &bytes[..bytes.len() - 1]).unwrap();
    assert!(CollisionMap::load(packed.path()).is_err());
}

#[test]
fn malformed_page_hides_affected_targets_without_discarding_healthy_pages() {
    let dir = compact(&fixture(1024, wall));
    let file = dir.path().join("fog-of-war.bin");
    let mut bytes = fs::read(&file).unwrap();
    let start = storage::PACKED_HEADER + storage::BLOCK_HEADER;
    let size = u16::from_le_bytes(bytes[start - 2..start].try_into().unwrap()) as usize;
    bytes[start..start + size].fill(0);
    let mut digest = crc32fast::Hasher::new();
    digest.update(&bytes[storage::PACKED_HEADER..]);
    digest.update(&bytes[8..16]);
    bytes[16..20].copy_from_slice(&digest.finalize().to_le_bytes());
    fs::write(file, bytes).unwrap();
    let mut map = CollisionMap::load(dir.path()).unwrap();
    map.change(|geometry| {
        geometry.pages.capacity = 64;
        geometry.pages.limit = 128;
    });
    assert!(map.visible([512.25, 0., 0.], [513.75, 0., 0.]));
    for _ in 0..2 {
        assert!(!map.visible([0.25, 0., 0.], [1.75, 0., 0.]));
        assert!(map.geometry.reported_error.load(Ordering::Relaxed));
        assert_eq!((pages(&map), answers(&map)), (vec![1], 1));
    }
    assert!(map.visible([513.75, 0., 0.], [512.25, 0., 0.]));
}

#[test]
#[ignore = "requires FX_FOG_ROOT with the exported game collision file"]
fn full_map_cache_sweep() {
    let root = std::env::var_os("FX_FOG_ROOT").unwrap();
    let mut map = CollisionMap::load(Path::new(&root)).unwrap();
    let geometry = &map.geometry;
    let mut count = 0;
    for (key, block) in geometry.blocks.iter().enumerate() {
        geometry
            .page_blocker(key, Ray::new([0.; 3], [0.; 3]))
            .unwrap();
        count += usize::from(block.triangles);
    }
    let (blocks, capacity) = (geometry.blocks.len(), geometry.pages.capacity);
    let packs = |map: &CollisionMap| locked(&map.geometry.pages.loader).packs;
    assert!((2 * capacity..2 * capacity + 64).contains(&packs(&map)));
    map.trim();
    assert!((capacity - 64..=capacity).contains(&packs(&map)));
    println!("FOG_SWEEP triangles={count} blocks={blocks} capacity={capacity}");
    map.clear_cache();
    assert!(pages(&map).is_empty());
    assert!(!map.visible([301., -980., 36.8], [308., -980., 36.8]));
    assert!(map.visible([306., -961., 36.8], [306., -966., 36.8]));
}
