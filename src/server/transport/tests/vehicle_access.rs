use super::*;

struct ProbePeer {
    host: Host<StdUdpSocket>,
    peer: PeerID,
    width: usize,
    first_object: u16,
}

impl ProbePeer {
    async fn connect(server: SocketAddr, guid: u64) -> Result<Self> {
        let (mut host, peer, extended) = connect_rpc_comparison_peer(server, guid).await?;
        host.peer_mut(peer)
            .send(DATA_CHANNEL, &message("msgRequestObjectIds", &[]))?;
        host.flush();
        let (_, grant) = next_kind(&mut host, packet_type("msgObjectIds")).await;
        let (_, ranges) = read_message(grant.data()).unwrap();
        Ok(Self {
            host,
            peer,
            width: if extended { 16 } else { 13 },
            first_object: u16::from_le_bytes(ranges[2..4].try_into()?) + 1,
        })
    }

    async fn create(&mut self, object: u16, net_type: u64, tree: &[(usize, u64)]) {
        let bits = tree.iter().map(|(width, _)| width).sum::<usize>();
        let bytes = bits.div_ceil(8);
        let mut fields = vec![
            (3, 5),
            (32, 7),
            (3, 1),
            (16, 14),
            (self.width, object.into()),
            (32, 0),
            (4, net_type),
            (12, bytes as u64),
        ];
        fields.extend_from_slice(tree);
        fields.push((bytes * 8 - bits, 0));
        send_transform_test_clones(&mut self.host, self.peer, &fields);
        next_kind(&mut self.host, packet_type("msgPackedAcks")).await;
    }

    async fn create_player(&mut self) {
        self.create(
            self.first_object,
            11,
            &[(self.width, 5), (5, 0b11001), (14, 0)],
        )
        .await;
    }
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust vehicle access fixture"]
async fn drives_vehicle_access_comparison_peers() -> Result<()> {
    let server = std::env::var("FX_VEHICLE_ACCESS_ADDRESS")?.parse()?;
    let guid = u64::from(getrandom::u32()?) * 2;
    let mut ped_owner = ProbePeer::connect(server, guid).await?;
    let mut vehicle_owner = ProbePeer::connect(server, guid + 1).await?;
    ped_owner.create_player().await;
    vehicle_owner.create_player().await;
    let ped = ped_owner.first_object;
    let vehicle = vehicle_owner.first_object + 1;
    let width = vehicle_owner.width;
    vehicle_owner
        .create(
            vehicle,
            0,
            &[
                (width, 110),
                (32, rage_hash("adder".bytes()).into()),
                (4, 7),
                (16, 0),
                (1, 0),
                (19, 1000),
                (3, 0),
                (32, 0),
                (3, 0),
                (width, 1),
                (1, 1),
                (8, 0),
            ],
        )
        .await;
    let name = b"vehicle_access:probe\0";
    let args = rmp_serde::to_vec(&(ped, vehicle))?;
    vehicle_owner.host.peer_mut(vehicle_owner.peer).send(
        GAME_CHANNEL,
        &message(
            pistol::SERVER_EVENT,
            &[&(name.len() as u16).to_le_bytes(), name, &args],
        ),
    )?;
    vehicle_owner.host.flush();

    let resource = rage_hash("native_vehicle_access".bytes());
    let vehicle_argument = u32::from(vehicle).to_le_bytes();
    let ped_calls: [(u64, &[&[u8]]); 11] = [
        (
            0xf75b_0d62_9e1c_063d,
            &[&vehicle_argument, &(-1_i32).to_le_bytes()],
        ),
        (
            0xf75b_0d62_9e1c_063d,
            &[&vehicle_argument, &2_i32.to_le_bytes()],
        ),
        (
            0x9a7d_0914_11c5_f684,
            &[&vehicle_argument, &3_i32.to_le_bytes()],
        ),
        (
            0x9a7d_0914_11c5_f684,
            &[&vehicle_argument, &(-2_i32).to_le_bytes()],
        ),
        (
            0xc20e_50aa_46d0_9ca8,
            &[
                &vehicle_argument,
                &5000_i32.to_le_bytes(),
                &(-1_i32).to_le_bytes(),
                &1.5_f32.to_le_bytes(),
                &8_i32.to_le_bytes(),
                &44_i32.to_le_bytes(),
            ],
        ),
        (
            0xc20e_50aa_46d0_9ca8,
            &[
                &vehicle_argument,
                &(-1_i32).to_le_bytes(),
                &3_i32.to_le_bytes(),
                &0.75_f32.to_le_bytes(),
                &16_i32.to_le_bytes(),
                &(-99_i32).to_le_bytes(),
            ],
        ),
        (
            0x504d_54df_3f6f_2247,
            &[&300_i32.to_le_bytes(), &16_i32.to_le_bytes()],
        ),
        (
            0x504d_54df_3f6f_2247,
            &[&(-1_i32).to_le_bytes(), &0_i32.to_le_bytes()],
        ),
        (
            0xd3db_ce61_a490_be02,
            &[&vehicle_argument, &256_i32.to_le_bytes()],
        ),
        (
            0xd3db_ce61_a490_be02,
            &[&vehicle_argument, &(-1_i32).to_le_bytes()],
        ),
        (
            0xf75b_0d62_9e1c_063d,
            &[&vehicle_argument, &0_i32.to_le_bytes()],
        ),
    ];
    let check_ped_owner = async {
        for (hash, args) in ped_calls {
            expect_rpc(&mut ped_owner.host, hash, resource, u32::from(ped), args).await;
        }
    };
    let check_vehicle_owner = async {
        for _ in 0..2 {
            expect_rpc(
                &mut vehicle_owner.host,
                0x7f93_691a_b4b9_2272,
                resource,
                u32::from(vehicle),
                &[],
            )
            .await;
        }
    };
    tokio::join!(check_ped_owner, check_vehicle_owner);
    tokio::join!(
        expect_no_observer_rpc(ped_owner.host),
        expect_no_observer_rpc(vehicle_owner.host),
    );
    Ok(())
}
