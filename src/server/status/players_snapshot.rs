use super::*;
use tower::ServiceExt;

fn join(sessions: &Sessions, n: u16) -> (SocketAddr, u16) {
    let peer = SocketAddr::from(([127, 0, 0, 1], 2000 + n));
    let token = sessions
        .admit(peer.ip(), n.into(), format!("Private{n}"))
        .unwrap();
    let (id, _) = sessions.connect(peer, &n.to_string(), &token).unwrap();
    (peer, id)
}

fn populated_sessions() -> Sessions {
    let sessions = Sessions::new(128);
    for n in 1..128 {
        join(&sessions, n);
    }
    sessions
}

fn public_body(count: usize) -> String {
    let row = r#"{"endpoint":"127.0.0.1","id":0,"identifiers":[],"name":"Player","ping":0}"#;
    format!("[{}]", vec![row; count].join(","))
}

#[test]
fn refreshes_both_views_after_join_and_leave() {
    let sessions = populated_sessions();
    let state = StartupState::new(&Default::default());
    StartupState::write(&state).set_players_token(crate::config::PlayersToken::new("fixture"));
    let status = StatusResponses::new(state, &[], Some(sessions.clone())).0;
    let uri = Uri::from_static("/players.json");
    let headers = HeaderMap::new();
    let mut auth = HeaderMap::new();
    auth.insert("x-players-token", HeaderValue::from_static("fixture"));
    let public = |now| status.players_at(&headers, &uri, now);
    let private = |now| status.players_at(&auth, &uri, now);
    let start = Instant::now();
    let before = public(start);
    let original = private(start);
    assert_eq!(before, public_body(127));
    let (peer, id) = join(&sessions, 128);
    let joined = start + Duration::from_secs(1);
    let stale = joined - Duration::from_nanos(1);
    assert_eq!(public(stale), before);
    assert_eq!(private(stale), original);
    let full = private(joined);
    let rows: Vec<Value> = serde_json::from_slice(&full).unwrap();
    assert_eq!(rows.len(), 128);
    assert!(
        rows.iter()
            .any(|row| row["id"] == id && row["name"] == "Private128")
    );
    let anonymous = public(joined);
    assert_eq!(anonymous, public_body(128));
    sessions.disconnect(peer, id);
    let left = joined + Duration::from_secs(1);
    let stale = left - Duration::from_nanos(1);
    assert_eq!(public(stale), anonymous);
    assert_eq!(private(stale), full);
    assert_eq!(public(left), before);
    assert_eq!(private(left), original);
}

#[tokio::test]
#[ignore = "release performance probe"]
async fn cached_anonymous_players_128() {
    let sessions = populated_sessions();
    join(&sessions, 128);
    let state = StartupState::new(&Default::default());
    StartupState::write(&state).set_convar(b"sv_proxyIPRanges", b"127.0.0.1/32");
    let (app, _, _publisher) = router(state, &[], Some(sessions), PeerBlocks::default());
    let request = || async {
        let req = Request::builder()
            .uri("/players.json")
            .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 0))))
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
    };
    let expected = request().await;
    assert_eq!(expected, public_body(128));
    for _ in 0..5 {
        let mut samples = Vec::with_capacity(20_000);
        let start = Instant::now();
        for _ in 0..20_000 {
            let sent = Instant::now();
            let body = request().await;
            samples.push(sent.elapsed().as_nanos());
            assert_eq!(body, expected);
        }
        let elapsed = start.elapsed();
        samples.sort_unstable();
        println!(
            "players.json requests={} bytes={} elapsed={elapsed:?} req/s={:.0} p50={}ns p95={}ns p99={}ns",
            samples.len(),
            expected.len(),
            samples.len() as f64 / elapsed.as_secs_f64(),
            samples[9999],
            samples[18999],
            samples[19799]
        );
    }
}
