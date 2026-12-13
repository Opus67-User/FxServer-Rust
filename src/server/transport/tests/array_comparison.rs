use super::*;
use anyhow::{Context, ensure};

fn update(
    host: &mut Host<StdUdpSocket>,
    peer: PeerID,
    handler: u8,
    index: u16,
    bytes: &[u8],
) -> Result<()> {
    host.peer_mut(peer).send(
        GAME_CHANNEL,
        &message(
            ARRAY_UPDATE_MESSAGE,
            &[
                &[handler],
                &index.to_le_bytes(),
                &(bytes.len() as u16).to_le_bytes(),
                bytes,
            ],
        ),
    )?;
    host.flush();
    Ok(())
}

async fn expect_update(
    host: &mut Host<StdUdpSocket>,
    phase: &str,
    handler: u8,
    index: u32,
    bytes: &[u8],
) -> Result<u16> {
    let (channel, packet) = next_kind(host, packet_type(ARRAY_UPDATE_MESSAGE)).await;
    let (_, body) = read_message(packet.data()).context("missing array packet")?;
    ensure!(
        channel == GAME_CHANNEL && body.len() == 11 + bytes.len(),
        "invalid array packet"
    );
    ensure!(
        body[0] == handler
            && body[3..7] == index.to_le_bytes()
            && body[7..11] == (bytes.len() as u32).to_le_bytes()
            && body[11..] == *bytes,
        "array packet differed during {phase}: {body:?}"
    );
    println!("ARRAY-COMPARISON|{phase}|{handler}|{index}|{bytes:?}");
    Ok(u16::from_le_bytes([body[1], body[2]]))
}

async fn expect_silence(host: &mut Host<StdUdpSocket>, phase: &str) -> Result<()> {
    ensure!(
        tokio::time::timeout(
            Duration::from_millis(350),
            next_kind(host, packet_type(ARRAY_UPDATE_MESSAGE))
        )
        .await
        .is_err(),
        "unexpected array packet during {phase}"
    );
    println!("ARRAY-COMPARISON|{phase}|no-update");
    Ok(())
}

#[tokio::test]
#[ignore = "requires an isolated loopback stock or Rust array fixture"]
async fn drives_stock_array_comparison() -> Result<()> {
    let address: SocketAddr = std::env::var("FX_ARRAY_ADDRESS")?.parse()?;
    ensure!(address.ip().is_loopback(), "array fixture is loopback-only");
    let guid = u64::from(getrandom::u32()?);
    let (mut owner, owner_peer, _) = connect_rpc_comparison_peer(address, guid).await?;
    let (mut isolated, isolated_peer, _) = connect_rpc_comparison_peer(address, guid + 1).await?;
    let (mut observer, _, _) = connect_rpc_comparison_peer(address, guid + 2).await?;
    tokio::time::sleep(Duration::from_millis(350)).await;

    update(&mut owner, owner_peer, 4, 49, b"a\0b")?;
    let first = expect_update(&mut observer, "handler-4", 4, 49, b"a\0b").await?;
    expect_silence(&mut owner, "owner-echo").await?;
    expect_silence(&mut isolated, "other-bucket").await?;

    update(&mut owner, owner_peer, 7, 0, &[0x7d; 128])?;
    ensure!(expect_update(&mut observer, "handler-7", 7, 0, &[0x7d; 128]).await? == first);
    update(&mut isolated, isolated_peer, 4, 49, b"separate")?;
    expect_silence(&mut observer, "separate-ownership").await?;

    let (mut late, late_peer, _) = connect_rpc_comparison_peer(address, guid + 3).await?;
    ensure!(expect_update(&mut late, "late-handler-4", 4, 49, b"a\0b").await? == first);
    ensure!(expect_update(&mut late, "late-handler-7", 7, 0, &[0x7d; 128]).await? == first);

    update(&mut late, late_peer, 4, 49, b"competing")?;
    expect_silence(&mut observer, "competing-write").await?;
    update(&mut owner, owner_peer, 4, 49, b"")?;
    expect_silence(&mut observer, "explicit-release").await?;
    update(&mut late, late_peer, 4, 49, b"new owner")?;
    let second = expect_update(&mut observer, "after-release", 4, 49, b"new owner").await?;
    ensure!(first != second, "owner ID did not change");

    owner
        .peer_mut(owner_peer)
        .send(GAME_CHANNEL, &message("msgIQuit", &[b"Leaving\0"]))?;
    owner.flush();
    expect_silence(&mut observer, "disconnect-release").await?;
    update(&mut late, late_peer, 7, 0, b"new owner")?;
    ensure!(expect_update(&mut observer, "after-disconnect", 7, 0, b"new owner").await? == second);
    let (mut replacement, _, _) = connect_rpc_comparison_peer(address, guid + 4).await?;
    ensure!(
        expect_update(
            &mut replacement,
            "reused-slot-new-value",
            7,
            0,
            b"new owner"
        )
        .await?
            == second
    );
    expect_silence(&mut replacement, "reused-slot-old-value").await?;
    update(&mut late, late_peer, 4, 49, b"fresh")?;
    ensure!(
        expect_update(&mut replacement, "reused-slot-refresh", 4, 49, b"fresh").await? == second
    );
    Ok(())
}
