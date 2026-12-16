use super::*;
use crate::{
    config::ServerConfig,
    server::{status, wait_for_shutdown},
};
use axum::{Router, body::Bytes, http::StatusCode, routing::post};
use tokio::{net::TcpListener, sync::mpsc, task::JoinSet, time::sleep};

const DELAY: Duration = Duration::from_millis(250);

async fn measure(concurrent: bool, periodic: bool) {
    let state = StartupState::new(&ServerConfig::default());
    let mut servers = JoinSet::new();
    let (events, mut arrivals) = mpsc::unbounded_channel();
    for index in 0..3 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/heartbeat", listener.local_addr().unwrap());
        StartupState::write(&state).set_convar(
            format!("sv_master{}", index + 1).as_bytes(),
            endpoint.as_bytes(),
        );
        let events = events.clone();
        let route = post(move |body: Bytes| {
            let events = events.clone();
            async move {
                events.send((index, Instant::now(), body)).unwrap();
                if index < 2 {
                    sleep(DELAY).await;
                }
                if index == 0 {
                    StatusCode::SERVICE_UNAVAILABLE
                } else {
                    StatusCode::NO_CONTENT
                }
            }
        });
        servers.spawn(async move {
            axum::serve(listener, Router::new().route("/heartbeat", route))
                .await
                .unwrap();
        });
    }
    let listing =
        Listing::for_masters(&StartupState::read(&state), "fixture".into(), false).unwrap();
    assert_eq!(listing.destinations.len(), 3);
    assert!(!listing.has_udp());
    let (_, _, publisher) = status::router(state.clone(), &["fixture"], None, Default::default());
    let status = publisher.listing_snapshot();
    let expected = json!({
        "port": 30120,
        "listingToken": "fixture",
        "ipOverride": StartupState::read(&state).text_convar("sv_listingIpOverride"),
        "private": true,
        "fallbackData": status.borrow().fallback_data(),
    });
    let listings = if concurrent {
        listing
            .destinations
            .into_iter()
            .map(|destination| Listing {
                destinations: vec![destination],
                udp_destinations: vec![],
                token: listing.token.clone(),
            })
            .collect()
    } else {
        vec![listing]
    };
    let (shutdown, _) = watch::channel(None);
    let mut tasks = JoinSet::new();
    let mut start = Instant::now();
    for listing in listings {
        let stop = shutdown.subscribe();
        let run = listing.run(Some(30120), None, status.clone(), state.clone());
        tasks.spawn(async move {
            tokio::select! {
                () = run => panic!("listing stopped early"),
                () = wait_for_shutdown(stop) => {}
            }
        });
    }
    for round in 0..if periodic { 2 } else { 3 } {
        let mut times = [None; 3];
        let due = if periodic && round == 1 {
            INTERVAL
        } else {
            Duration::ZERO
        };
        for _ in 0..3 {
            let (index, time, body) =
                tokio::time::timeout_at(start + due + Duration::from_secs(8), arrivals.recv())
                    .await
                    .unwrap()
                    .unwrap();
            assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), expected);
            assert!(times[index].replace(time - start).is_none());
        }
        let times = times.map(Option::unwrap);
        eprintln!("concurrent={concurrent} round={round} arrivals={times:?}");
        assert!(times.iter().all(|time| *time >= due));
        if concurrent {
            assert!(times.into_iter().max().unwrap() - times.into_iter().min().unwrap() < DELAY);
        } else {
            assert!(times[1] >= times[0] + DELAY);
            assert!(times[2] >= times[1] + DELAY);
        }
        sleep(DELAY + Duration::from_millis(50)).await;
        if !periodic && round < 2 {
            start = Instant::now();
            StartupState::read(&state).listing_refresh.send(()).unwrap();
        }
    }
    StartupState::read(&state).listing_refresh.send(()).unwrap();
    let (_, _, body) = timeout(Duration::from_secs(3), arrivals.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), expected);
    let stopping = Instant::now();
    shutdown.send(Some("fixture".into())).unwrap();
    timeout(DELAY, tasks.join_all()).await.unwrap();
    eprintln!("concurrent={concurrent} shutdown={:?}", stopping.elapsed());
    sleep(DELAY * 2).await;
    let mut extra = 0;
    while let Ok((_, _, body)) = arrivals.try_recv() {
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), expected);
        extra += 1;
    }
    assert!(extra <= if concurrent { 2 } else { 0 });
    servers.shutdown().await;
}

#[tokio::test]
#[ignore = "loopback timing probe"]
async fn sequential_delivery() {
    measure(false, false).await;
}

#[tokio::test]
#[ignore = "loopback timing probe"]
async fn concurrent_delivery() {
    measure(true, false).await;
}

#[tokio::test]
#[ignore = "waits for the real three-minute heartbeat interval"]
async fn periodic_delivery() {
    assert_eq!(INTERVAL, Duration::from_secs(180));
    tokio::join!(measure(false, true), measure(true, true));
}
