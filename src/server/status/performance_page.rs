use super::*;
use crate::performance::{EventRow, LoopRow, Page, ProcessRow, ResourceRow, Snapshot, Usage};
use tower::ServiceExt;

const HOSTILE: &str = "</script><img src=x onerror=alert(1)>\"\u{0}";

fn sample() -> Snapshot {
    let usage = |cpu, memory| Usage {
        cpu: Some(cpu),
        memory: Some(memory),
    };
    let resource = |name: &str, kind, cpu, longest| ResourceRow {
        name: name.into(),
        kind,
        cpu,
        longest,
        memory: 9_400_000,
        bytes_in: 1800.0,
        events_in: 21.0,
        bytes_out: 64_000.0,
        events_out: 55.5,
        ..ResourceRow::default()
    };
    let event = |name: Option<&str>, cpu, calls| EventRow {
        name: name.map(Into::into),
        cpu,
        calls,
        calls_per_second: 3.0,
        longest: cpu / 10.0,
        bytes_in: 70_000,
        resource: Some("garage".into()),
        ..EventRow::default()
    };
    let mut events = vec![
        event(Some("garage:open"), 5100.0, 330),
        event(Some(HOSTILE), 240.0, 9000),
        event(None, 1.0, 12),
        EventRow {
            sent: 800,
            sent_per_second: 6.0,
            bytes_out: 5_000_000,
            ..event(Some("hud:update"), 0.0, 0)
        },
    ];
    events.extend((0..300).map(|number| event(Some(&format!("shop:item{number}")), 0.5, 1)));
    Snapshot {
        uptime_seconds: 93_784,
        measured_seconds: 754,
        players: 48,
        server: usage(412.0, 1_900_000_000),
        loops: [("svNetwork", 0.4), ("svSync", 3.1), ("svMain", 61.0)]
            .map(|(name, longest)| LoopRow {
                name,
                average: Some(longest / 4.0),
                longest: Some(longest),
            })
            .into(),
        hitches: 2,
        last_hitch: Some("server thread hitch warning: timer interval of 301 milliseconds".into()),
        resources: vec![
            resource("garage", "Lua", 310.0, 299.0),
            resource("chat", "Lua", 1.2, 0.3),
            ResourceRow {
                process: Some(usage(20.0, 71_000_000)),
                ..resource("screencapture", "JavaScript", 12.0, 8.0)
            },
            ResourceRow {
                process: Some(Usage::default()),
                ..resource("webhooks", "JavaScript", 0.1, 1.0)
            },
            resource("vMenu", "C#", 0.2, 1.0),
        ],
        processes: vec![ProcessRow {
            name: "C#",
            resources: vec!["vMenu".into()],
            usage: usage(4.0, 120_000_000),
        }],
        events,
    }
}

fn site() -> (Router, Arc<Page>) {
    let state = StartupState::new(&crate::config::ServerConfig::default());
    let page = Arc::clone(&StartupState::read(&state).performance);
    let (app, _, publisher) = router(state, &[], None, PeerBlocks::default());
    std::mem::forget(publisher);
    (app, page)
}

async fn get(app: &Router, path: &str, token: Option<&str>) -> (StatusCode, HeaderMap, String) {
    let mut request = Request::builder()
        .uri(path)
        .extension(ConnectInfo(SocketAddr::from(([192, 0, 2, 1], 4000))));
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let request = request.body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    let body = String::from_utf8(body.to_vec()).unwrap();
    (parts.status, parts.headers, body)
}

fn token(page: &Page) -> String {
    let address = page.address().unwrap();
    address.strip_prefix("/rustperf#").unwrap().to_owned()
}

#[tokio::test]
async fn a_closed_page_looks_like_an_unknown_path() {
    let (app, page) = site();
    page.open().unwrap();
    let old = token(&page);
    page.publish(sample());
    page.close();
    page.publish(sample());
    let unknown = get(&app, "/unknown", None).await;
    for path in ["/rustperf", "/rustperf/data"] {
        let (status, headers, body) = get(&app, path, Some(&old)).await;
        assert_eq!((status, &headers), (unknown.0, &unknown.1));
        assert_eq!(body, unknown.2.replace("/unknown", path));
    }
    page.open().unwrap();
    assert_ne!(token(&page), old);
    let (status, ..) = get(&app, "/rustperf/data", Some(&old)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn only_the_right_token_gets_the_data() {
    let (app, page) = site();
    page.open().unwrap();
    page.publish(sample());
    let right = token(&page);
    for wrong in [None, Some(""), Some("0"), Some(&right[1..])] {
        let (status, _, body) = get(&app, "/rustperf/data", wrong).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(!body.contains("garage"));
    }
    let path = format!("/rustperf/data?token={right}");
    let (status, ..) = get(&app, &path, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, ..) = get(&app, "/rustperf/data", Some("0")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    let (status, headers, body) = get(&app, "/rustperf/data", Some(&right)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let data: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(data["events"][1]["name"], HOSTILE);
    assert_eq!(data["resources"][0]["name"], "garage");
    assert_eq!(data["resources"][3]["process"]["cpu"], Value::Null);
}

#[tokio::test]
async fn the_page_is_one_protected_file() {
    let (app, page) = site();
    page.open().unwrap();
    let (status, headers, body) = get(&app, "/rustperf", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains(&token(&page)));
    assert!(!body.contains("innerHTML") && !body.contains("style=\""));
    assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let policy = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    for rule in [
        "default-src 'none'",
        "script-src 'sha256-",
        "connect-src 'self'",
        "frame-ancestors 'none'",
    ] {
        assert!(policy.contains(rule), "{policy}");
    }
}

#[tokio::test]
#[ignore = "serves sample data on 127.0.0.1:30199 until it is stopped"]
async fn serves_the_page_with_sample_data() {
    let (app, page) = site();
    page.open().unwrap();
    println!("http://127.0.0.1:30199{}", page.address().unwrap());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:30199")
        .await
        .unwrap();
    let app = app.into_make_service_with_connect_info::<SocketAddr>();
    let mut server = std::pin::pin!(axum::serve(listener, app).into_future());
    loop {
        page.publish(sample());
        let second = tokio::time::sleep(Duration::from_secs(1));
        tokio::select! {
            () = second => {}
            _ = &mut server => return,
        }
    }
}
