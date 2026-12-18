use super::collision::CollisionMap;
use std::{path::Path, time::Instant};

const SITES: [[f32; 3]; 12] = [
    [195., -934., 31.],
    [304., -980., 36.8],
    [-915., -1138., 2.],
    [-270., 6217., 31.],
    [1650., 3600., 35.],
    [1885., 2577., 45.],
    [440., -984., 31.],
    [1205., -1250., 35.],
    [-1045., -2750., 21.],
    [-635., -235., 39.],
    [-420., 1160., 326.],
    [-1110., 4900., 216.],
];

fn measure(
    map: &CollisionMap,
    name: &str,
    sites: &[[f32; 3]],
    width: usize,
    spacing: f32,
    moving: bool,
) {
    let count = width * width;
    let mut elapsed = Vec::new();
    let mut visible = 0u64;
    let mut hash = 0u64;
    for frame in 0..30 {
        let start = Instant::now();
        for [x, y, z] in sites {
            let at = |i: usize| {
                let step = if moving { (frame as f32) * 0.13 } else { 0. };
                let offset = (width - 1) as f32 * 0.5;
                [
                    x + (i % width) as f32 * spacing - offset * spacing + step,
                    y + (i / width) as f32 * spacing - offset * spacing
                        + if i.is_multiple_of(2) { step } else { -step },
                    *z,
                ]
            };
            for i in 0..count {
                for j in 0..count {
                    if i != j {
                        let found = u64::from(map.visible(at(i), at(j)));
                        hash = hash.wrapping_mul(0x100000001b3) ^ found;
                        visible += found;
                    }
                }
            }
        }
        elapsed.push(start.elapsed().as_micros());
    }
    let first = elapsed.remove(0);
    elapsed.sort_unstable();
    println!(
        "FOG_QUERY {name} pairs={} visible={visible} hash={hash:016x} first_us={first} median_us={} p95_us={} max_us={}",
        count * (count - 1) * sites.len(),
        elapsed[14],
        elapsed[27],
        elapsed[28]
    );
}

#[test]
#[ignore = "requires FX_FOG_ROOT with the exported game collision file"]
fn visibility_profile() {
    let root = std::env::var_os("FX_FOG_ROOT").unwrap();
    let start = Instant::now();
    let map = CollisionMap::load(Path::new(&root)).unwrap();
    println!("FOG_LOAD ms={}", start.elapsed().as_millis());
    for (a, b, visible) in [
        ([195., -934., 31.], [203., -934., 31.], true),
        ([301., -980., 36.8], [308., -980., 36.8], false),
        ([306., -961., 36.8], [306., -966., 36.8], true),
    ] {
        assert_eq!(map.visible(a, b), visible);
        assert_eq!(map.visible(b, a), visible);
    }
    measure(&map, "plaza", &SITES[..1], 8, 3., false);
    measure(&map, "city", &SITES[1..2], 8, 6., true);
    measure(&map, "dispersed", &SITES, 4, 8., true);
    measure(&map, "long", &SITES[..2], 5, 65., true);
}
