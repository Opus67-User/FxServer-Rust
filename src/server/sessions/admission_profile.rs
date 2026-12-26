use super::*;
use std::net::Ipv4Addr;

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
