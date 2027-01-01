use sha2::Digest;

use super::super::super::{BitOutput, ClientClone, ClientPacket, Replication};
use super::super::tests::{compact, fixture};
use super::*;
use std::sync::mpsc;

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
        self.layers(resources).map(|layers| layers.map)
    }

    fn layers(&mut self, resources: &[&str]) -> Option<MapLayers> {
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
    map.set_layers(server.layers(&["map"]).unwrap());
    for point in [[100., 0., 0.], [900., 0., 0.]] {
        assert!(blocked_along_x(&map, point));
        assert!(!map.clear_segment([point[0] - 1., 0., 0.], [point[0] + 1., 0., 0.]));
    }
    map.clear_cache();
    assert!(blocked_along_x(&map, [900., 0., 0.]));
    map.set_layers(server.layers(&[]).unwrap());
    assert!(!blocked_along_x(&map, [900., 0., 0.]));
    assert!(blocked_along_x(&map, [100., 0., 0.]));
}

#[test]
fn interiors_use_their_map_placement_and_rotation() {
    let position = [2000., 500., 40.];
    for (file, scripted) in [
        ("club_room.ybn", 0),
        ("club_shell_col.ybn", 0),
        ("club_room.ybn", 1),
        ("hi@club_room.ybn", 1),
        ("!club_room.ybn", 0),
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
        let map = server.update(&["club"]).unwrap().expect(file);
        assert!(blocked_along_y(&map, [2000., 510., 40.]));
        assert!(!blocked_along_x(&map, [2010., 500., 40.]));
        assert!(!blocked_along_x(&map, [10., 0., 0.]));
    }
}

#[test]
fn a_scripted_interior_blocks_everywhere_it_can_appear_unless_another_one_shares_the_place() {
    let mut server = Server::new();
    server.write(
        "resources/club/stream/club_room.ybn",
        &ybn([10., 0., 0.], 1),
    );
    let mut places = placed("club_room", 160, [2000., 500., 40.], QUARTER_TURN);
    places.extend(placed("club_room", 160, [3000., 500., 40.], QUARTER_TURN));
    places.extend(placed("other_room", 160, [3000., 500., 40.], QUARTER_TURN));
    server.write(
        "resources/club/stream/club.ymap",
        &Builder::meta(&[map_data(1), ("CMloInstanceDef", places)]),
    );
    let map = server.update(&["club"]).unwrap().unwrap();
    assert!(blocked_along_y(&map, [2000., 510., 40.]));
    assert!(!blocked_along_y(&map, [3000., 510., 40.]));
}

#[test]
fn a_resource_collision_file_replaces_the_game_walls_where_the_game_places_the_interior() {
    let mut server = Server::new();
    server.write(
        FILE,
        &prop_library(
            &[("interior_shell", false)],
            &[
                ("shops", "shop", "interior_shell", [300., 0., 30.]),
                ("event", "shop", "interior_shell", [400., 0., 30.]),
            ],
        ),
    );
    let mut map = open_world();
    map.set_layers(server.layers(&[]).unwrap());
    for x in [300., 400.] {
        assert!(blocked_along_x(&map, [x, 0., 30.]));
    }
    server.write(
        "resources/custom/stream/hi@shop.ybn",
        &ybn([10., 0., 0.], 1),
    );
    map.set_layers(server.layers(&["custom"]).unwrap());
    for x in [300., 400.] {
        assert!(!blocked_along_x(&map, [x, 0., 30.]));
        assert!(blocked_along_x(&map, [x + 10., 0., 30.]));
    }
    assert!(!blocked_along_x(&map, [10., 0., 0.]));
}

#[test]
fn a_custom_map_can_place_a_game_interior_somewhere_else() {
    let mut server = Server::new();
    server.write(
        FILE,
        &prop_library(
            &[("interior_shell", false)],
            &[("shops", "shop", "interior_shell", [300., 0., 30.])],
        ),
    );
    server.write(
        "resources/custom/stream/second_shop.ymap",
        &Builder::meta(&[
            map_data(0),
            (
                "CMloInstanceDef",
                placed("shop", 160, [700., 0., 30.], [0., 0., 0., 1.]),
            ),
        ]),
    );
    let mut map = open_world();
    map.set_layers(server.layers(&["custom"]).unwrap());
    for x in [300., 700.] {
        assert!(blocked_along_x(&map, [x, 0., 30.]), "{x}");
    }
}

#[test]
fn replacing_one_style_of_a_game_apartment_opens_the_walls_all_styles_share() {
    let mut server = Server::new();
    server.write(
        FILE,
        &prop_library(
            &[("interior_shell", false)],
            &[
                ("flat_a", "style_a", "interior_shell", [300., 0., 30.]),
                ("flat_b", "style_b", "interior_shell", [300., 0., 30.]),
            ],
        ),
    );
    let mut map = open_world();
    map.set_layers(server.layers(&[]).unwrap());
    assert!(blocked_along_x(&map, [300., 0., 30.]));
    server.write(
        "resources/custom/stream/style_a.ybn",
        &ybn([10., 0., 0.], 1),
    );
    map.set_layers(server.layers(&["custom"]).unwrap());
    for x in [300., 310.] {
        assert!(!blocked_along_x(&map, [x, 0., 30.]), "{x}");
    }
}

#[test]
fn a_script_loaded_game_interior_gives_way_to_a_custom_one_at_the_same_place() {
    let mut server = Server::new();
    server.write(
        FILE,
        &prop_library(
            &[("interior_shell", false)],
            &[
                ("scripted_a", "clinic", "interior_shell", [300., 0., 30.]),
                ("scripted_b", "office", "interior_shell", [400., 0., 30.]),
                ("shops", "shop", "interior_shell", [500., 0., 30.]),
            ],
        ),
    );
    let mut map = open_world();
    map.set_layers(server.layers(&[]).unwrap());
    for x in [300., 400., 500.] {
        assert!(blocked_along_x(&map, [x, 0., 30.]), "{x}");
    }
    server.write(
        "resources/custom/stream/my_clinic.ybn",
        &ybn([10., 0., 0.], 113),
    );
    let mut rooms = placed("my_clinic", 160, [290., 0., 30.], [0., 0., 0., 1.]);
    rooms.extend(placed("my_shop", 160, [500., 0., 30.], [0., 0., 0., 1.]));
    server.write(
        "resources/custom/stream/custom.ymap",
        &Builder::meta(&[map_data(0), ("CMloInstanceDef", rooms)]),
    );
    map.set_layers(server.layers(&["custom"]).unwrap());
    assert!(!blocked_along_x(&map, [300., 0., 30.]));
    for x in [400., 500.] {
        assert!(blocked_along_x(&map, [x, 0., 30.]), "{x}");
    }
}

#[test]
fn only_walls_of_an_interior_that_can_appear_are_reported_as_unplaced() {
    let server = Server::new();
    let place = |x| [x, 500., 40.];
    let mut rooms = placed("placed_room", 160, place(2000.), [0., 0., 0., 1.]);
    rooms.extend(placed("second_room", 160, place(3000.), [0., 0., 0., 1.]));
    let mut shared = placed("style_a", 160, place(4000.), [0., 0., 0., 1.]);
    shared.extend(placed("style_b", 160, place(4000.), [0., 0., 0., 1.]));
    for file in ["placed_room", "unused_room", "leftover_col", "style_a"] {
        server.write(
            &format!("resources/assets/stream/{file}.ybn"),
            &ybn([10., 0., 0.], 1),
        );
    }
    let types = ["placed_room", "second_room", "unused_room"].map(|name| archetype(name, 240, 0));
    server.write(
        "resources/assets/stream/assets.ytyp",
        &Builder::meta(&[("CMloArchetypeDef", types.concat())]),
    );
    server.write(
        "resources/assets/stream/styles.ymap",
        &Builder::meta(&[map_data(1), ("CMloInstanceDef", shared)]),
    );
    let unclear = || {
        let roots = [server.root.path().join("resources/assets")];
        let assets = find_assets(server.root.path(), &roots);
        let mut issues = Issues::default();
        let models = index(&assets, 1, &mut issues);
        models
            .bounds
            .iter()
            .filter(|(_, file)| {
                let data = load(&file.path, &mut Issues::default()).unwrap();
                models.bound_transforms(file, &data, None).is_none()
            })
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(unclear(), ["style_a"]);
    server.write(
        "resources/assets/stream/rooms.ymap",
        &Builder::meta(&[map_data(0), ("CMloInstanceDef", rooms)]),
    );
    assert_eq!(unclear(), ["style_a"]);
    let mut manifest = b"PSIN".to_vec();
    manifest.extend(rage_hash(*b"leftover_col").to_be_bytes());
    server.write("resources/assets/stream/_manifest.ymf", &manifest);
    assert_eq!(unclear(), ["leftover_col", "style_a"]);
}

#[test]
#[ignore = "requires FX_FOG_ROOT with both exported game collision files"]
fn the_walls_of_the_scrapyard_hall_hide_players() {
    let root = PathBuf::from(std::env::var_os("FX_FOG_ROOT").unwrap());
    let mut map = CollisionMap::load(&root).unwrap();
    let row = |y: f32| (0..12).map(move |step| [-618. + step as f32 * 4., y, 28.]);
    let inside: Vec<Point> = row(-1628.).chain(row(-1616.)).collect();
    let outside: Vec<Point> = row(-1642.).chain(row(-1650.)).collect();
    let visible = |map: &CollisionMap, from: &[Point], to: &[Point]| {
        from.iter()
            .flat_map(|&from| to.iter().map(move |&to| (from, to)))
            .filter(|&(from, to)| from != to && map.visible(from, to))
            .count()
    };
    let through_walls = visible(&map, &outside, &inside);
    let indoors = visible(&map, &inside, &inside);
    map.set_layers(MapCollision::default().update(&root, &[]).unwrap());
    let still_through_walls = visible(&map, &outside, &inside);
    let still_indoors = visible(&map, &inside, &inside);
    println!(
        "FOG_HALL pairs={} through_walls={through_walls}->{still_through_walls} indoors={indoors}->{still_indoors}",
        outside.len() * inside.len()
    );
    assert!(still_through_walls * 4 < through_walls);
    assert!(still_indoors > 0);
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
        archetype("door", 144, 1 << 26),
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

const CRATE: u32 = 1 << 17;

fn panel(x: f32) -> Vec<[Point; 3]> {
    let points = [[x, -1., -1.], [x, 1., -1.], [x, 1., 1.], [x, -1., 1.]];
    [[0, 1, 2], [2, 3, 0]]
        .map(|corners| corners.map(|corner: usize| points[corner]))
        .to_vec()
}

fn prop_library(models: &[(&str, bool)], groups: &[(&str, &str, &str, Point)]) -> Vec<u8> {
    let mut data = (models.len() as u32).to_le_bytes().to_vec();
    let mut shapes = Vec::new();
    for (name, movable) in models {
        data.extend(rage_hash(name.bytes()).to_le_bytes());
        let shell = name.starts_with("interior_shell");
        data.extend((u16::from(*movable) | u16::from(shell) << 1).to_le_bytes());
        let triangles = panel(0.);
        data.extend((triangles.len() as u16).to_le_bytes());
        let shape: Vec<u8> = triangles
            .iter()
            .flatten()
            .flatten()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        let shape = miniz_oxide::deflate::compress_to_vec(&shape, 6);
        data.extend((shapes.len() as u32).to_le_bytes());
        data.extend((shape.len() as u32).to_le_bytes());
        shapes.extend(shape);
    }
    data.extend((groups.len() as u32).to_le_bytes());
    for (map, interior, model, position) in groups {
        let hash = |name: &str| {
            if name.is_empty() {
                0
            } else {
                rage_hash(name.bytes())
            }
        };
        data.extend(hash(map).to_le_bytes());
        data.extend(hash(interior).to_le_bytes());
        data.extend(1_u32.to_le_bytes());
        let index = models.iter().position(|(name, _)| name == model).unwrap();
        data.extend((index as u32).to_le_bytes());
        let width = f32::from(!map.starts_with("scripted_"));
        for value in position.iter().chain(&[0., 0., 0., 1., width, 1.]) {
            data.extend(value.to_le_bytes());
        }
    }
    let mut file = b"FXPROPS1".to_vec();
    file.extend((data.len() as u32).to_le_bytes());
    let mut body = miniz_oxide::deflate::compress_to_vec(&data, 6);
    file.extend((body.len() as u32).to_le_bytes());
    body.extend(shapes);
    file.extend(sha2::Sha256::digest(&body));
    file.extend(body);
    file
}

fn open_world() -> CollisionMap {
    let far = compact(&fixture(1, |_| {
        (1, [[9000., 0., 0.], [9000., 1., 0.], [9000., 0., 1.]])
    }));
    CollisionMap::load(far.path()).unwrap()
}

#[test]
fn base_game_props_hide_players_where_the_game_and_custom_maps_place_them() {
    let mut server = Server::new();
    server.write(
        FILE,
        &prop_library(
            &[("container", false), ("dumpster", true)],
            &[
                ("street_props", "", "container", [100., 0., 30.]),
                ("street_props", "", "dumpster", [200., 0., 30.]),
                ("shops", "shop", "container", [300., 0., 30.]),
            ],
        ),
    );
    let entities = |flags: u32| {
        let mut list = placed("container", 128, [400., 0., 30.], [0., 0., 0., 1.]);
        list.extend(placed("dumpster", 128, [500., 0., 30.], QUARTER_TURN));
        list.extend(placed("unknown_prop", 128, [600., 0., 30.], QUARTER_TURN));
        Builder::meta(&[map_data(flags), ("CEntityDef", list)])
    };
    server.write("resources/custom/stream/my_map.ymap", &entities(0));
    server.write("resources/scripted/stream/event.ymap", &entities(1));
    let mut map = open_world();
    for x in [100., 200., 300., 400.] {
        assert!(!blocked_along_x(&map, [x, 0., 30.]));
    }

    map.set_layers(server.layers(&["scripted"]).unwrap());
    for x in [100., 200., 300.] {
        assert!(blocked_along_x(&map, [x, 0., 30.]), "{x}");
        assert!(!blocked_along_x(&map, [x, 4., 30.]));
    }
    assert!(!blocked_along_x(&map, [400., 0., 30.]));

    map.set_layers(server.layers(&["custom"]).unwrap());
    assert!(blocked_along_x(&map, [400., 0., 30.]));
    assert!(blocked_along_y(&map, [500., 0., 30.]));
    assert!(!blocked_along_x(&map, [500., 0., 30.]));
    assert!(!blocked_along_y(&map, [600., 0., 30.]));

    server.write(
        "resources/custom/stream/street_props.ymap",
        &Builder::meta(&[map_data(0)]),
    );
    server.write(
        "resources/custom/stream/shop.ytyp",
        &Builder::meta(&[("CMloArchetypeDef", archetype("shop", 240, 0))]),
    );
    map.set_layers(server.layers(&["custom"]).unwrap());
    for x in [100., 200., 300.] {
        assert!(!blocked_along_x(&map, [x, 0., 30.]), "{x}");
    }
    assert!(blocked_along_x(&map, [400., 0., 30.]));
}

#[test]
fn a_moved_prop_stops_hiding_players_until_the_game_puts_it_back() {
    let mut server = Server::new();
    server.write(
        FILE,
        &prop_library(
            &[("container", false), ("dumpster", true)],
            &[
                ("street", "", "container", [100., 0., 30.]),
                ("street", "", "dumpster", [200., 0., 30.]),
            ],
        ),
    );
    let mut map = open_world();
    map.set_layers(server.layers(&[]).unwrap());
    assert!(blocked_along_x(&map, [200., 0., 30.]));
    let path = ([197., 0., 30.], [203., 0., 30.]);
    assert!(!map.clear_segment(path.0, path.1));
    map.displace_prop(7, [200., 0., 31.]);
    assert!(blocked_along_x(&map, [200., 0., 30.]));
    map.displace_prop(7, [200.1, -0.1, 30.1]);
    map.displace_prop(8, [200., 0., 30.]);
    map.displace_prop(9, [100., 0., 30.]);
    assert!(!blocked_along_x(&map, [200., 0., 30.]));
    assert!(map.clear_segment(path.0, path.1));
    assert!(blocked_along_x(&map, [100., 0., 30.]));
    map.restore_prop(7);
    assert!(!blocked_along_x(&map, [200., 0., 30.]));
    map.restore_prop(8);
    assert!(blocked_along_x(&map, [200., 0., 30.]));
    assert!(!map.clear_segment(path.0, path.1));
}

#[test]
fn restarting_a_script_resource_does_not_load_the_maps_again() {
    let server = Server::new();
    server.write("resources/map/stream/hall.ybn", &ybn([900., 0., 0.], 1));
    server.write("fog-of-war-maps/tower.ybn", &ybn([700., 0., 0.], 1));
    let root = server.root.path();
    let resources = ["first", "map", "last"].map(|name| root.join("resources").join(name));
    let [first, map, last] = &resources;
    let mut maps = MapCollision::default();
    assert!(maps.update(root, &resources).is_some());
    for started in [
        vec![map.clone(), last.clone()],
        vec![map.clone(), last.clone(), first.clone()],
        vec![map.clone()],
    ] {
        assert!(maps.update(root, &started).is_none(), "{started:?}");
    }
    assert!(maps.update(root, &[]).is_some());
}

fn map_object(object_id: u16, owned_by: usize, [x, y, z]: Point) -> ClientClone {
    let mut creation = BitOutput::default();
    creation.write(13, 98);
    creation.write(5, owned_by);
    for value in [x, y] {
        creation.write(1, usize::from(value < 0.));
        creation.write(30, (f64::from(value.abs()) / 27648. * 1073741823.) as usize);
    }
    creation.write(31, ((f64::from(z) + 1700.) / 4416. * 2147483647.) as usize);
    creation.write(24, 0);
    ClientClone::Create {
        object_id,
        entity_type: 5,
        uniqifier: 14,
        creation_token: 0,
        payload: creation.bytes,
    }
}

#[test]
fn a_networked_map_object_opens_the_place_it_was_pushed_away_from() {
    let server = Server::new();
    let place = [-812.25, 143.5, 71.75];
    server.write(
        FILE,
        &prop_library(&[("crate", true)], &[("street", "", "crate", place)]),
    );
    let mut sync = Replication {
        collision: Some(open_world()),
        ..Replication::default()
    };
    sync.add_peer(1);
    let layers = |server: &Server| {
        MapCollision::default()
            .update(server.root.path(), &[])
            .unwrap()
    };
    let blocked = |sync: &Replication| blocked_along_x(sync.collision.as_ref().unwrap(), place);
    let map = sync.collision.as_mut().unwrap();
    map.set_layers(layers(&server));
    assert!(blocked(&sync));
    let create = |sync: &mut Replication, object, owned_by| {
        let clone = map_object(object, owned_by, place);
        sync.handle(1, ClientPacket::Clones(vec![clone]), |_| true)
            .unwrap();
        assert!(sync.entities.contains_key(&object));
    };
    create(&mut sync, 20, 4);
    assert!(blocked(&sync));
    create(&mut sync, 21, 0);
    create(&mut sync, 22, 2);
    assert!(!blocked(&sync));
    sync.remove_entity(21, None);
    let (sender, updates) = mpsc::channel();
    sync.map_collisions = Some(updates);
    sender.send(layers(&server)).unwrap();
    sync.receive_maps();
    assert!(!blocked(&sync));
    sync.remove_entity(22, None);
    assert!(blocked(&sync));
}

#[test]
fn a_narrow_prop_cannot_reject_the_reported_camera_but_a_wide_one_does() {
    let mut server = Server::new();
    server.write(
        FILE,
        &prop_library(
            &[("container", false)],
            &[("street", "", "container", [100., 0., 30.])],
        ),
    );
    let mut map = open_world();
    map.set_layers(server.layers(&[]).unwrap());
    assert!(!map.clear_segment([98., 0., 30.], [102., 0., 30.]));
    assert!(map.clear_segment([98., 0.8, 30.], [102., 0.8, 30.]));
    assert!(!map.clear_segment([98., 0.5, 30.], [102., 0.5, 30.]));
}

#[test]
fn custom_objects_block_while_doors_stay_transparent() {
    let mut server = Server::new();
    let mut model = Builder::new(512);
    model.link(200, 208);
    model.wall(208, [0.; 3], 1);
    let model = model.file();
    let mut types = Vec::new();
    let mut list = Vec::new();
    for (i, (name, flags)) in [("house", 0), ("crate", CRATE), ("door", CRATE | 1 << 26)]
        .into_iter()
        .enumerate()
    {
        server.write(&format!("resources/map/stream/{name}.ydr"), &model);
        types.extend(archetype(name, 144, flags));
        list.extend(placed(
            name,
            128,
            [100. * i as f32, 0., 30.],
            [0., 0., 0., 1.],
        ));
    }
    server.write(
        "resources/map/stream/types.ytyp",
        &Builder::meta(&[("CBaseArchetypeDef", types)]),
    );
    server.write(
        "resources/map/stream/map.ymap",
        &Builder::meta(&[map_data(0), ("CEntityDef", list)]),
    );
    let mut map = open_world();
    map.set_layers(server.layers(&["map"]).unwrap());
    assert!(blocked_along_x(&map, [0., 0., 30.]));
    assert!(blocked_along_x(&map, [100., 0., 30.]));
    assert!(!blocked_along_x(&map, [200., 0., 30.]));
    map.displace_prop(1, [100., 0., 30.]);
    map.displace_prop(2, [0., 0., 30.]);
    assert!(blocked_along_x(&map, [0., 0., 30.]));
    assert!(!blocked_along_x(&map, [100., 0., 30.]));
}

#[test]
fn a_damaged_prop_library_is_rejected_without_losing_resource_maps() {
    let valid = prop_library(
        &[("container", false)],
        &[("street", "", "container", [100., 0., 30.])],
    );
    let mut damaged = valid.clone();
    damaged[20] ^= 1;
    for bytes in [
        &valid[..valid.len() - 8],
        &valid[..30],
        &damaged,
        b"FXPROPS0",
    ] {
        let mut server = Server::new();
        server.write(FILE, bytes);
        server.write("resources/map/stream/hall.ybn", &ybn([900., 0., 0.], 1));
        assert!(Library::load(server.root.path()).is_err());
        let layers = server.layers(&["map"]).unwrap();
        assert!(layers.props.is_none());
        assert!(blocked_along_x(&layers.map.unwrap(), [900., 0., 0.]));
    }
}

#[test]
#[ignore = "requires FX_FOG_ROOT with both exported game collision files"]
fn game_props_close_the_sight_lines_the_exterior_map_leaves_open() {
    const OFF_SEAM: f32 = 0.013;
    let root = PathBuf::from(std::env::var_os("FX_FOG_ROOT").unwrap());
    let started = std::time::Instant::now();
    let mut map = CollisionMap::load(&root).unwrap();
    let placed = Library::load(&root)
        .unwrap()
        .placed(|_, _, _| false, |_, _| false)
        .unwrap();
    let mut sites = Vec::new();
    for (model, transform) in &placed {
        let ([x0, y0, z0], [x1, y1, z1]) = model.extent();
        let [width, depth] = [x1 - x0, y1 - y0];
        if !(1.0..15.).contains(&width.max(depth)) || !(1.9..10.).contains(&(z1 - z0)) {
            continue;
        }
        let middle = [(x0 + x1) / 2., (y0 + y1) / 2., z0 + 1.];
        let side = if width < depth {
            [width / 2. + 1.5, OFF_SEAM, 0.]
        } else {
            [OFF_SEAM, depth / 2. + 1.5, 0.]
        };
        let at = |sign: f32| {
            transform.apply(std::array::from_fn(|axis| middle[axis] + side[axis] * sign))
        };
        sites.push((at(-1.), at(1.)));
    }
    let open: Vec<_> = sites.iter().map(|&(a, b)| map.visible(a, b)).collect();
    let layers = MapCollision::default().update(&root, &[]).unwrap();
    println!("FOG_PROPS ready_ms={}", started.elapsed().as_millis());
    map.set_layers(layers);
    let hidden = sites
        .iter()
        .zip(&open)
        .filter(|&(&(a, b), &open)| open && !map.visible(a, b))
        .count();
    let before = open.iter().filter(|&&open| open).count();
    println!(
        "FOG_PROPS sites={} visible_without_props={before} hidden_by_props={hidden}",
        sites.len()
    );
    assert!(hidden * 3 > before);
}

#[test]
fn props_are_read_from_the_file_only_near_a_ray_and_dropped_again() {
    let names: Vec<_> = (0..6).map(|i| format!("prop{i}")).collect();
    let models: Vec<_> = names.iter().map(|name| (name.as_str(), false)).collect();
    let place = |i: usize| [100. * i as f32, 0., 30.];
    let groups: Vec<_> = (0..12)
        .map(|i| ("street", "", names[i % 6].as_str(), place(i)))
        .collect();
    let mut server = Server::new();
    server.write(FILE, &prop_library(&models, &groups));
    let mut layers = server.layers(&[]).unwrap();
    layers.props.as_mut().unwrap().keep_at_most(2);
    let mut map = open_world();
    map.set_layers(layers);
    let loaded = |map: &CollisionMap| map.geometry.props.as_ref().unwrap().loaded();
    assert_eq!(loaded(&map), 0);
    for round in 0..3 {
        for i in 0..12 {
            assert!(blocked_along_x(&map, place(i)), "{round} {i}");
            assert!(!blocked_along_x(&map, [100. * i as f32, 4., 30.]));
        }
        assert_eq!(loaded(&map), 6);
        for _ in 0..12 {
            map.trim();
        }
        assert_eq!(loaded(&map), 2);
        map.forget_answers();
    }
    map.clear_cache();
    assert_eq!(loaded(&map), 0);
    assert!(blocked_along_x(&map, place(3)));
}

#[test]
fn a_prop_that_cannot_be_read_again_hides_players_instead_of_showing_them() {
    let mut server = Server::new();
    server.write(
        FILE,
        &prop_library(
            &[("container", false), ("dumpster", false)],
            &[
                ("street", "", "container", [100., 0., 30.]),
                ("street", "", "dumpster", [200., 0., 30.]),
            ],
        ),
    );
    let mut layers = server.layers(&[]).unwrap();
    layers.props.as_mut().unwrap().damage(0);
    let mut map = open_world();
    map.set_layers(layers);
    let open = [100., 200.].map(|x| map.clear_segment([x - 2., 0.8, 30.], [x + 2., 0.8, 30.]));
    assert_eq!(open.iter().filter(|&&open| open).count(), 1);
    assert!(!map.view().is_complete());
    assert!(map.visible([0., 0., 30.], [50., 0., 30.]));
}
