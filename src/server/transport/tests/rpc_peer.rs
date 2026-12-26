use super::*;

pub(super) async fn expect_rpc(
    client: &mut Host<StdUdpSocket>,
    hash: u64,
    resource: u32,
    context: u32,
    fields: &[&[u8]],
) {
    let (channel, packet) = next_kind(client, packet_type("msgRpcNative")).await;
    assert_eq!(channel, GAME_CHANNEL);
    let (_, body) = read_message(packet.data()).unwrap();
    let data = [
        &hash.to_le_bytes()[..],
        &resource.to_le_bytes(),
        &context.to_le_bytes(),
    ];
    let expected = data
        .into_iter()
        .chain(fields.iter().copied())
        .flatten()
        .copied()
        .collect::<Vec<_>>();
    assert_eq!(body, expected);
}
