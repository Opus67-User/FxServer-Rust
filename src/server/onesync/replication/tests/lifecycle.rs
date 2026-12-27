use super::*;

#[test]
fn orphan_policy_tracks_the_first_owner_across_vehicle_transfer() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    near_player(&mut sync, &world, 10, 1);
    near_player(&mut sync, &world, 20, 2);
    sync.handle(
        10,
        ClientPacket::Clones(vec![
            land_entity(25, 0, 2),
            land_entity(26, 0, 2),
            land_entity(27, 0, 2),
        ]),
        |_| true,
    )
    .unwrap();
    for object in [25, 26, 27] {
        let entity = world.entity_for_object(object).unwrap();
        assert!(world.resolve_creation(entity.handle, true));
        set_position(
            &mut sync.entities.get_mut(&object).unwrap().tree,
            16,
            17,
            512,
            false,
        );
    }
    let first = world.entity_for_object(25).unwrap().handle;
    let kept = world.entity_for_object(26).unwrap().handle;
    world.set_entity_orphan_mode(first, crate::server::OrphanMode::DeleteOnFirstOwnerDrop);
    world.set_entity_orphan_mode(kept, crate::server::OrphanMode::Keep);
    sync.frame(20, 25).unwrap();
    assert_eq!(sync.transfer_entity(10, 20, 25), [(25, 20)]);
    assert_eq!(world.entity_for_handle(first).unwrap().owner, 20);
    assert_eq!(sync.remove_peer(10), [(26, 20), (27, 20)]);
    assert!(world.entity_for_handle(first).is_none());
    assert_eq!(world.entity_for_object(27).unwrap().owner, 20);
    assert_eq!(world.entity_for_handle(kept).unwrap().owner, 20);
    sync.process_world(50);
    assert_eq!(world.entity_for_handle(kept).unwrap().owner, 20);
    world.set_entity_orphan_mode(kept, crate::server::OrphanMode::DeleteOnFirstOwnerDrop);
    sync.process_world(60);
    assert!(world.entity_for_handle(kept).is_none());
}

#[test]
fn distant_script_vehicle_returns_to_its_connected_first_owner() {
    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    near_player(&mut sync, &world, 10, 1);
    near_player(&mut sync, &world, 20, 2);
    sync.handle(
        10,
        ClientPacket::Clones(vec![land_entity(25, 0, 2), land_entity(26, 0, 2)]),
        |_| true,
    )
    .unwrap();
    let mut script = BitOutput::default();
    script.write(1, 1);
    script.write(32, 0x1234);
    for object in [25, 26] {
        let handle = world.entity_for_object(object).unwrap().handle;
        assert!(world.resolve_creation(handle, true));
        set_position(
            &mut sync.entities.get_mut(&object).unwrap().tree,
            16,
            17,
            512,
            false,
        );
    }
    let tree = &mut sync.entities.get_mut(&25).unwrap().tree;
    tree.nodes[9] = Some(NodeData {
        bits: script.bytes,
        len: script.offset,
    });
    let data = tree.entity_data(0);
    assert_eq!(data.flags.script_hash, Some(0x1234));
    world.update_entity(25, data);
    sync.frame(20, 25).unwrap();
    for object in [25, 26] {
        assert_eq!(sync.transfer_entity(10, 20, object), [(object, 20)]);
    }
    for player in [1, 2] {
        set_position(
            &mut sync.entities.get_mut(&player).unwrap().tree,
            28,
            29,
            if player == 1 { 10 } else { 512 },
            true,
        );
    }
    sync.players.get_mut(&10).unwrap().visible.clear();
    let mut observed = sync.remove_peer(20);
    observed.sort_unstable();
    assert_eq!(observed, [(25, 10)]);
    assert!(sync.players[&10].owned.contains(&25));
    assert_eq!(world.entity_for_object(25).unwrap().owner, 10);
    assert!(world.entity_for_object(26).is_none());
    assert!(!sync.frame(10, 50).unwrap().is_empty());
    assert!(sync.players[&10].visible.contains_key(&25));
    assert!(sync.remove_peer(10).is_empty());
    assert!(world.entity_for_object(25).is_none());
}

#[tokio::test]
async fn replicated_positions_drive_colshape_lua_events_and_owner_cleanup() -> anyhow::Result<()> {
    use crate::{
        config::{ServerConfig, StartupState},
        resources::ResourceCatalog,
        scripting::{CommandRequest, ScriptRuntime},
        server::ServerEvent,
    };
    use std::{fs, time::Duration};
    use tokio::sync::mpsc;

    fn write_update(node: &Node, bits: &mut BitOutput, nodes: &[Option<NodeData>]) {
        if node.modes & UPDATE == 0 || node.additional {
            return;
        }
        match node.kind {
            NodeKind::Group(children) => {
                if node.gate & UPDATE != 0 {
                    bits.write(1, 1);
                }
                for child in children {
                    write_update(child, bits, nodes);
                }
            }
            NodeKind::Data(index) => {
                let data = nodes[index].as_ref();
                if node.gate & UPDATE != 0 {
                    bits.write(1, usize::from(data.is_some()));
                }
                if let Some(data) = data {
                    bits.write(13, data.len);
                    let mut reader = data.reader();
                    for _ in 0..data.len {
                        bits.write(1, reader.read(1).unwrap());
                    }
                }
            }
        }
    }

    fn position_update(z_offset: usize) -> ClientPacket {
        let mut sector = BitOutput::default();
        sector.write(10, 512);
        sector.write(10, 512);
        sector.write(6, 25);
        let mut offset = BitOutput::default();
        offset.write(24, 0);
        offset.write(12, z_offset);
        let mut nodes = vec![None; NODE_COUNT].into_boxed_slice();
        nodes[16] = Some(NodeData {
            bits: sector.bytes,
            len: sector.offset,
        });
        nodes[17] = Some(NodeData {
            bits: offset.bytes,
            len: offset.offset,
        });
        let mut payload = BitOutput::default();
        payload.write(1, 0);
        write_update(&AUTOMOBILE_TREE, &mut payload, &nodes);
        ClientPacket::Clones(vec![ClientClone::Sync {
            object_id: 25,
            uniqifier: 14,
            payload: payload.bytes,
        }])
    }

    async fn next_report(receiver: &mut mpsc::Receiver<ServerEvent>) -> (Vec<u8>, Vec<u8>) {
        match tokio::time::timeout(Duration::from_secs(2), receiver.recv())
            .await
            .unwrap()
            .unwrap()
        {
            ServerEvent::Resource { name, payload, .. } => (name, payload),
            _ => panic!("unexpected server event"),
        }
    }

    let world = ScriptWorld::default();
    let mut sync = Replication::default();
    sync.set_script_world(world.clone());
    sync.add_peer(10);
    sync.handle(
        10,
        ClientPacket::Clones(vec![create(24), land_entity(25, 0, 2)]),
        |_| true,
    );
    let entity = world.entity_for_object(25).unwrap().handle;

    let directory = tempfile::tempdir()?;
    let root = directory.path().join("resources");
    for (resource, script) in [
        (
            "owner",
            r#"
assert(CreateColshapeSphere(0.0, 0.0, 94.0, 10.0) == 0)
local filtered = CreateColshapeCircle(0.0, 0.0, 10.0)
SetColshapeEntityType(filtered, 0, false)
"#,
        ),
        (
            "observer",
            r#"
AddEventHandler('onColshapeEnter', function(entity, shape)
    TriggerClientEvent('shape:enter', -1, entity, shape)
end)
AddEventHandler('onColshapeExit', function(entity, shape)
    TriggerClientEvent('shape:exit', -1, entity, shape)
end)
AddEventHandler('onServerResourceStop', function(resource)
    if resource == 'owner' then
        TriggerClientEvent('shape:released', -1, DoesColshapeExist(0), DoesColshapeExist(1))
    end
end)
"#,
        ),
    ] {
        let path = root.join(resource);
        fs::create_dir_all(&path)?;
        fs::write(
            path.join("fxmanifest.lua"),
            "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'probe.lua'",
        )?;
        fs::write(path.join("probe.lua"), script)?;
    }
    let mut config = ServerConfig::default();
    config.server_root = directory.path().to_path_buf();
    config.start_resources = vec!["owner".into(), "observer".into()];
    let (transmit, mut reports) = mpsc::channel(16);
    let (command, commands) = mpsc::channel(1);
    let (output, _output) = mpsc::channel(1);
    let (_incoming, mut incoming) = mpsc::channel(1);
    let (_http_request, http_requests) = mpsc::channel(1);
    let mut runtime = ScriptRuntime::start_with_state(
        &ResourceCatalog::discover(&root)?,
        &config,
        StartupState::new(&config),
        None,
        Some(transmit),
        Some(world),
    )?;
    let expected = rmp_serde::to_vec(&(entity, 0))?;
    let exercise = async {
        sync.handle(10, position_update(4095), |_| true);
        assert_eq!(
            next_report(&mut reports).await,
            (b"shape:enter".to_vec(), expected.clone())
        );
        sync.handle(10, position_update(0), |_| true);
        assert_eq!(
            next_report(&mut reports).await,
            (b"shape:exit".to_vec(), expected.clone())
        );
        sync.handle(10, position_update(4095), |_| true);
        assert_eq!(
            next_report(&mut reports).await,
            (b"shape:enter".to_vec(), expected.clone())
        );
        sync.remove_peer(10);
        assert_eq!(
            next_report(&mut reports).await,
            (b"shape:exit".to_vec(), expected)
        );
        command
            .send(CommandRequest::Terminal("stop owner".into()))
            .await
            .unwrap();
        assert_eq!(
            next_report(&mut reports).await,
            (b"shape:released".to_vec(), vec![0x92, 0xc2, 0xc2])
        );
    };
    tokio::select! {
        () = exercise => {}
        _ = runtime.run(&config, commands, output, &mut incoming, http_requests, |_| {}) => unreachable!(),
    }
    Ok(())
}
