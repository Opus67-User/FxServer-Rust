use super::super::tests::{compact, fixture};
use super::*;

struct Builder(Vec<u8>);

impl Builder {
    fn new(root: usize) -> Self {
        Self(vec![0; root])
    }

    fn put(&mut self, offset: usize, bytes: impl AsRef<[u8]>) {
        let bytes = bytes.as_ref();
        self.0[offset..offset + bytes.len()].copy_from_slice(bytes);
    }

    fn floats(&mut self, offset: usize, values: &[f32]) {
        for (i, value) in values.iter().enumerate() {
            self.put(offset + 4 * i, value.to_le_bytes());
        }
    }

    fn block(&mut self, size: usize) -> usize {
        let start = self.0.len().next_multiple_of(16);
        self.0.resize(start + size, 0);
        start
    }

    fn link(&mut self, offset: usize, target: usize) {
        self.put(offset, (0x5000_0000 + target as u64).to_le_bytes());
    }

    fn file(mut self) -> Vec<u8> {
        let size = self.0.len().next_power_of_two().max(512);
        self.0.resize(size, 0);
        let mut file = b"RSC7".to_vec();
        file.extend(43_u32.to_le_bytes());
        file.extend(((1 << 27) | (size / 512).ilog2()).to_le_bytes());
        file.extend(0_u32.to_le_bytes());
        file.extend(miniz_oxide::deflate::compress_to_vec(&self.0, 6));
        file
    }

    fn wall(&mut self, bound: usize, center: Point, material: u8) {
        self.put(bound + 16, [8]);
        let [x, y, z] = center;
        self.floats(bound + 32, &[x, y + 4., z + 4.]);
        self.floats(bound + 48, &[x, y - 4., z - 4.]);
        self.floats(bound + 144, &[0.5; 3]);
        self.floats(bound + 160, &center);
        self.put(bound + 208, 4_u32.to_le_bytes());
        self.put(bound + 212, 2_u32.to_le_bytes());
        self.put(bound + 288, [1]);
        let vertices = self.block(24);
        for (i, [y, z]) in [[-8_i16, -8], [8, -8], [8, 8], [-8, 8]].iter().enumerate() {
            self.put(vertices + 6 * i + 2, y.to_le_bytes());
            self.put(vertices + 6 * i + 4, z.to_le_bytes());
        }
        let polygons = self.block(32);
        for (i, corners) in [[0_u16, 0x8001, 2], [2, 3, 0]].iter().enumerate() {
            for (j, corner) in corners.iter().enumerate() {
                self.put(polygons + 16 * i + 4 + 2 * j, corner.to_le_bytes());
            }
        }
        let materials = self.block(32);
        self.put(materials, [material]);
        let ids = self.block(16);
        for (offset, target) in [
            (136, polygons),
            (176, vertices),
            (240, materials),
            (280, ids),
        ] {
            self.link(bound + offset, target);
        }
    }

    fn meta(blocks: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut file = Self::new(112);
        let table = file.block(16 * blocks.len());
        file.link(48, table);
        file.put(76, (blocks.len() as u16).to_le_bytes());
        for (i, (name, data)) in blocks.iter().enumerate() {
            let start = file.block(data.len());
            file.put(start, data);
            file.put(table + 16 * i, rage_hash(name.bytes()).to_le_bytes());
            file.put(table + 16 * i + 4, (data.len() as u32).to_le_bytes());
            file.link(table + 16 * i + 8, start);
        }
        file.file()
    }
}

fn ybn(center: Point, material: u8) -> Vec<u8> {
    let mut file = Builder::new(304);
    file.wall(0, center, material);
    file.file()
}

fn placed(name: &str, size: usize, position: Point, rotation: [f32; 4]) -> Vec<u8> {
    let mut entity = Builder::new(size);
    entity.put(8, rage_hash(name.bytes()).to_le_bytes());
    entity.floats(32, &position);
    entity.floats(48, &rotation);
    entity.floats(64, &[1., 1.]);
    entity.0
}

fn archetype(name: &str, size: usize, flags: u32) -> Vec<u8> {
    let mut archetype = Builder::new(size);
    archetype.put(12, flags.to_le_bytes());
    archetype.put(88, rage_hash(name.bytes()).to_le_bytes());
    archetype.0
}

fn map_data(flags: u32) -> (&'static str, Vec<u8>) {
    let mut map = Builder::new(512);
    map.put(16, flags.to_le_bytes());
    ("CMapData", map.0)
}

struct Server {
    root: tempfile::TempDir,
    maps: MapCollision,
}

impl Server {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
            maps: MapCollision::default(),
        }
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let path = self.root.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn update(&mut self, resources: &[&str]) -> Option<Option<CollisionMap>> {
        let roots: Vec<_> = resources
            .iter()
            .map(|name| self.root.path().join("resources").join(name))
            .collect();
        self.maps.update(self.root.path(), &roots)
    }
}

const QUARTER_TURN: [f32; 4] = [
    0.,
    0.,
    std::f32::consts::FRAC_1_SQRT_2,
    std::f32::consts::FRAC_1_SQRT_2,
];

fn blocked_along_x(map: &CollisionMap, [x, y, z]: Point) -> bool {
    !map.visible([x - 3., y, z], [x + 3., y, z])
}

fn blocked_along_y(map: &CollisionMap, [x, y, z]: Point) -> bool {
    !map.visible([x, y - 3., z], [x, y + 3., z])
}

#[test]
fn world_collisions_follow_the_started_resources() {
    let mut server = Server::new();
    server.write(
        "resources/map/stream/deep/hall.ybn",
        &ybn([900., 50., 30.], 1),
    );
    server.write(
        "resources/map/stream/glass.ybn",
        &ybn([950., 50., 30.], 113),
    );
    let map = server.update(&["map"]).unwrap().unwrap();
    assert!(blocked_along_x(&map, [900., 50., 30.]));
    assert!(!blocked_along_x(&map, [950., 50., 30.]));
    assert!(server.update(&["map"]).is_none());
    assert!(server.update(&[]).unwrap().is_none());
    server.write("fog-of-war-maps/open.ybn", &ybn([1000., 0., 0.], 1));
    assert!(blocked_along_x(
        &server.update(&[]).unwrap().unwrap(),
        [1000., 0., 0.]
    ));
}

#[test]
fn a_resource_layer_combines_with_the_base_map_and_can_be_replaced() {
    let mut server = Server::new();
    server.write("resources/map/stream/hall.ybn", &ybn([900., 0., 0.], 1));
    let base = compact(&fixture(2, |i| {
        let points = [
            [100., -4., -4.],
            [100., 4., -4.],
            [100., 4., 4.],
            [100., -4., 4.],
        ];
        let corners = [[0, 1, 2], [2, 3, 0]][i];
        (1, corners.map(|corner: usize| points[corner]))
    }));
    let mut map = CollisionMap::load(base.path()).unwrap();
    assert!(!blocked_along_x(&map, [900., 0., 0.]));
    map.set_layer(server.update(&["map"]).unwrap());
    for point in [[100., 0., 0.], [900., 0., 0.]] {
        assert!(blocked_along_x(&map, point));
        assert!(!map.clear_segment([point[0] - 1., 0., 0.], [point[0] + 1., 0., 0.]));
    }
    map.clear_cache();
    assert!(blocked_along_x(&map, [900., 0., 0.]));
    map.set_layer(None);
    assert!(!blocked_along_x(&map, [900., 0., 0.]));
    assert!(blocked_along_x(&map, [100., 0., 0.]));
}

#[test]
fn interiors_use_their_map_placement_and_rotation() {
    let position = [2000., 500., 40.];
    for (file, scripted, expected) in [
        ("club_room.ybn", 0, true),
        ("club_shell_col.ybn", 0, true),
        ("club_room.ybn", 1, false),
    ] {
        let mut server = Server::new();
        server.write(
            &format!("resources/club/stream/{file}"),
            &ybn([10., 0., 0.], 1),
        );
        server.write(
            "resources/club/stream/club.ytyp",
            &Builder::meta(&[("CMloArchetypeDef", archetype("club_room", 240, 0))]),
        );
        server.write(
            "resources/club/stream/club.ymap",
            &Builder::meta(&[
                map_data(scripted),
                (
                    "CMloInstanceDef",
                    placed("club_room", 160, position, QUARTER_TURN),
                ),
            ]),
        );
        let map = server.update(&["club"]).unwrap();
        assert_eq!(map.is_some(), expected, "{file}");
        if let Some(map) = map {
            assert!(blocked_along_y(&map, [2000., 510., 40.]));
            assert!(!blocked_along_x(&map, [2010., 500., 40.]));
            assert!(!blocked_along_x(&map, [10., 0., 0.]));
        }
    }
}

#[test]
fn only_static_models_with_readable_collision_block_sight() {
    let mut server = Server::new();
    let mut model = Builder::new(208);
    let bound = model.block(304);
    model.link(200, bound);
    model.wall(bound, [0.; 3], 1);
    let model = model.file();
    for name in ["tower", "door"] {
        server.write(&format!("resources/city/stream/{name}.ydr"), &model);
    }
    server.write("resources/city/stream/locked.ydr", b"FXAPprotected");
    let fixed = [
        archetype("tower", 144, 32),
        archetype("door", 144, 0),
        archetype("locked", 144, 32),
    ]
    .concat();
    server.write(
        "resources/city/stream/city.ytyp",
        &Builder::meta(&[("CBaseArchetypeDef", fixed)]),
    );
    let entities = [
        placed("tower", 128, [700., 0., 0.], [0., 0., 0., 1.]),
        placed("door", 128, [800., 0., 0.], [0., 0., 0., 1.]),
        placed("locked", 128, [850., 0., 0.], [0., 0., 0., 1.]),
    ]
    .concat();
    server.write(
        "resources/city/stream/city.ymap",
        &Builder::meta(&[map_data(0), ("CEntityDef", entities)]),
    );
    let map = server.update(&["city"]).unwrap().unwrap();
    assert!(blocked_along_x(&map, [700., 0., 0.]));
    assert!(!blocked_along_x(&map, [800., 0., 0.]));
    assert!(!blocked_along_x(&map, [850., 0., 0.]));
}

#[test]
fn composite_children_keep_their_transform_and_skip_non_map_collision() {
    let mut file = Builder::new(176);
    file.put(16, [10]);
    file.put(160, 2_u16.to_le_bytes());
    let children = file.block(16);
    let matrices = file.block(128);
    let flags = file.block(16);
    file.link(112, children);
    file.link(120, matrices);
    file.link(144, flags);
    for (i, (x, flag)) in [(600., 2_u32), (650., 1 << 13)].into_iter().enumerate() {
        let bound = file.block(304);
        file.wall(bound, [0.; 3], 1);
        file.link(children + 8 * i, bound);
        for axis in 0..3 {
            file.floats(matrices + 64 * i + 20 * axis, &[1.]);
        }
        file.floats(matrices + 64 * i + 48, &[x, 0., 0.]);
        file.put(flags + 8 * i, flag.to_le_bytes());
    }
    let mut server = Server::new();
    server.write("resources/map/stream/parts.ybn", &file.file());
    let map = server.update(&["map"]).unwrap().unwrap();
    assert!(blocked_along_x(&map, [600., 0., 0.]));
    assert!(!blocked_along_x(&map, [650., 0., 0.]));
}

#[test]
fn damaged_and_protected_files_do_not_discard_readable_maps() {
    let mut server = Server::new();
    let good = ybn([900., 0., 0.], 1);
    server.write("resources/map/stream/good.ybn", &good);
    server.write("resources/map/stream/short.ybn", &good[..good.len() / 2]);
    server.write("resources/map/stream/empty.ybn", b"");
    server.write("resources/map/stream/locked.ybn", b"FXAPprotected");
    let mut looped = Builder::new(176);
    looped.put(16, [10]);
    looped.put(160, 1_u16.to_le_bytes());
    let child = looped.block(8);
    looped.link(112, child);
    looped.link(child, 0);
    server.write("resources/map/stream/looped.ybn", &looped.file());
    let map = server.update(&["map"]).unwrap().unwrap();
    assert!(blocked_along_x(&map, [900., 0., 0.]));

    let data = resource::unpack(&good).unwrap();
    for offset in (0..data.len()).step_by(3) {
        let mut damaged = data.clone();
        damaged[offset] ^= 0xff;
        let mut output = Vec::new();
        let _ = resource::triangles(&damaged, 0, Transform::IDENTITY, 0, &mut output);
    }
}
