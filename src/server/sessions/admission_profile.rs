use super::*;
use std::net::Ipv4Addr;

#[test]
#[ignore = "release session admission benchmark"]
fn profile_session_admission() {
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    for players in [100u16, 500, 1000] {
        let sessions = Sessions::new(players + 1);
        let mut clients = Vec::new();
        for id in 1..=players {
            let peer = SocketAddr::new(ip, 10000 + id);
            let token = sessions.admit(ip, id.into(), id.to_string()).unwrap();
            assert_eq!(
                sessions.connect(peer, &id.to_string(), &token).unwrap().0,
                id
            );
            clients.push((peer, rage_hash(token.bytes())));
        }
        let fresh = SocketAddr::new(ip, 20000);
        let started = Instant::now();
        for i in 0..100_000 {
            let (peer, hash) = clients[i % clients.len()];
            assert!(sessions.allows_token_hash(hash, peer));
            assert!(!sessions.allows_token_hash(hash, fresh));
        }
        let auth = started.elapsed();
        let started = Instant::now();
        for _ in 0..10_000 {
            let token = sessions.admit(ip, 2000, "joining".into()).unwrap();
            sessions.cancel_pending(fresh, "2000", &token);
        }
        let churn = started.elapsed();
        assert_eq!(sessions.live_entries().by_token_hash.len(), clients.len());
        let started = Instant::now();
        for _ in 0..10_000 {
            sessions.admit(ip, 2000, "joining".into()).unwrap();
        }
        println!(
            "{players} auth={auth:?} churn={churn:?} replace={:?}",
            started.elapsed()
        );
    }
}

#[test]
fn pending_token_cannot_take_a_bound_address_until_disconnect() {
    let sessions = Sessions::new(2);
    let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let peer = SocketAddr::new(ip, 30120);
    let pending = sessions.admit(ip, 1, "Pending".into()).unwrap();
    let hash = rage_hash(pending.bytes());
    let owner = sessions.admit(ip, 2, "Owner".into()).unwrap();
    assert_eq!(sessions.connect(peer, "2", &owner).unwrap().0, 2);
    assert_eq!(sessions.connect(peer, "2", &owner).unwrap().0, 2);
    assert!(!sessions.allows_token_hash(hash, peer));
    assert!(!sessions.validate_pending(peer, "1", &pending));
    sessions.cancel_pending(peer, "1", &pending);
    assert!(sessions.connect(peer, "1", &pending).is_none());
    sessions.disconnect(peer, 2);
    assert!(sessions.allows_token_hash(hash, peer));
    assert_eq!(sessions.connect(peer, "1", &pending).unwrap().0, 1);
    let renewed = sessions.admit(ip, 2, "Return".into()).unwrap();
    sessions.disconnect(peer, 1);
    assert_eq!(sessions.connect(peer, "2", &renewed).unwrap().0, 2);
    assert!(sessions.connect(peer, "2", &owner).is_none());
}
