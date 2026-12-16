#[path = "../src/server/commerce.rs"]
mod commerce;

use commerce::{Account, Secret, Service};
use std::{
    collections::HashSet,
    sync::mpsc,
    time::{Duration, Instant},
};

#[test]
fn pending_packages_are_coalesced_per_session_and_discarded_on_disconnect() -> anyhow::Result<()> {
    assert!(Service::configured(&Secret::default())?.is_none());
    let timeout = Duration::from_secs(10);
    let (requests, observed) = mpsc::channel();
    let (responses, replies) = mpsc::channel();
    let service = Service::start(move |user| {
        requests.send(user).unwrap();
        replies.recv_timeout(timeout).unwrap()
    })?;
    let ids = ["fivem:123".to_owned()];
    let now = Instant::now();
    let first = Account::default();
    assert!(!first.load(&service, &ids, now));
    assert_eq!(observed.recv_timeout(timeout)?, 123);
    assert!(!first.load(&service, &ids, now + timeout));

    let disconnected = Account::default();
    assert!(!disconnected.load(&service, &["fivem:456".into()], now));
    drop(disconnected);
    let barrier = Account::default();
    assert!(!barrier.load(&service, &["fivem:789".into()], now));
    responses.send(Some(HashSet::from([42])))?;
    assert_eq!(observed.recv_timeout(timeout)?, 789);
    assert!(first.loaded());
    assert!(first.owns(42));

    drop(barrier);
    let reconnected = Account::default();
    assert!(!reconnected.load(&service, &["fivem:789".into()], now));
    responses.send(Some(HashSet::from([99])))?;
    assert_eq!(observed.recv_timeout(timeout)?, 789);
    assert!(!reconnected.loaded());
    assert!(!reconnected.owns(99));
    responses.send(Some(HashSet::from([7])))?;
    drop(service);
    assert_eq!(
        observed.recv_timeout(timeout),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    assert!(reconnected.loaded());
    assert!(reconnected.owns(7));
    assert!(!reconnected.owns(99));
    Ok(())
}
