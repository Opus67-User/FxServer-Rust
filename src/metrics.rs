use std::{
    collections::{BTreeMap, HashMap},
    fmt::{self, Write},
    net::IpAddr,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use axum::{
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::config::{SharedStartupState, StartupState};
use crate::server::event_limits::{Bucket, Limit};

const BUCKETS: [(f64, &str); 14] = [
    (0.001, "0.001"),
    (0.002, "0.002"),
    (0.004, "0.004"),
    (0.006, "0.006"),
    (0.008, "0.008"),
    (0.010, "0.01"),
    (0.015, "0.015"),
    (0.020, "0.02"),
    (0.030, "0.03"),
    (0.050, "0.05"),
    (0.070, "0.07000000000000001"),
    (0.100, "0.1"),
    (0.150, "0.15"),
    (0.250, "0.25"),
];

#[derive(Clone, Copy)]
pub(crate) enum CredentialField {
    User,
    Password,
}

#[derive(Clone)]
pub(crate) struct CredentialUpdate {
    field: CredentialField,
    value: String,
}

impl CredentialUpdate {
    pub(crate) fn new(field: CredentialField, value: &str) -> Self {
        Self {
            field,
            value: value.to_owned(),
        }
    }
}

impl fmt::Debug for CredentialUpdate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CredentialUpdate { .. }")
    }
}

#[derive(Default)]
pub(crate) struct Credentials {
    user: String,
    password: String,
    expected: Option<[u8; 32]>,
}

impl Credentials {
    pub(crate) fn field(name: &str) -> Option<CredentialField> {
        if name.eq_ignore_ascii_case("sv_prometheusBasicAuthUser") {
            Some(CredentialField::User)
        } else if name.eq_ignore_ascii_case("sv_prometheusBasicAuthPassword") {
            Some(CredentialField::Password)
        } else {
            None
        }
    }

    pub(crate) fn from_convars(convars: &BTreeMap<String, String>) -> Self {
        let mut credentials = Self::default();
        for (name, value) in convars {
            if let Some(field) = Self::field(name) {
                credentials.update(&CredentialUpdate::new(field, value));
            }
        }
        credentials
    }

    pub(crate) fn update(&mut self, update: &CredentialUpdate) {
        let destination = match update.field {
            CredentialField::User => &mut self.user,
            CredentialField::Password => &mut self.password,
        };
        destination.clone_from(&update.value);
        self.expected = if self.user.is_empty() && self.password.is_empty() {
            None
        } else {
            let pair = format!("{}:{}", self.user, self.password);
            let value = format!("Basic {}", STANDARD.encode(pair));
            Some(Sha256::digest(value).into())
        };
    }

    fn authenticate(&self, headers: &HeaderMap) -> Result<bool, ()> {
        let Some(expected) = &self.expected else {
            return Ok(false);
        };
        headers
            .get(header::AUTHORIZATION)
            .filter(|value| bool::from(expected.ct_eq(Sha256::digest(value.as_bytes()).as_slice())))
            .map(|_| true)
            .ok_or(())
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Loop {
    Network,
    Sync,
    Main,
}

const LOOPS: [&str; 3] = ["svNetwork", "svSync", "svMain"];

#[derive(Clone, Default)]
pub(crate) struct Metrics(Arc<Mutex<Samples>>);

#[derive(Default)]
struct Samples {
    counters: Counters,
    peers: HashMap<IpAddr, Rate>,
}

#[derive(Clone, Default)]
struct Counters {
    ticks: [Histogram; LOOPS.len()],
    resources: BTreeMap<String, Histogram>,
}

#[derive(Clone, Default)]
struct Histogram {
    bins: [u64; BUCKETS.len()],
    count: u64,
    sum: f64,
}

impl Histogram {
    fn observe(&mut self, time: Duration) {
        let seconds = time.as_secs_f64();
        self.count += 1;
        self.sum += seconds;
        if let Some(index) = BUCKETS.iter().position(|(bound, _)| seconds <= *bound) {
            self.bins[index] += 1;
        }
    }

    fn format(&self, out: &mut String, family: &str, label: &str, value: &str) {
        let value = value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n");
        let labels = format!(r#"{label}="{value}""#);
        let _ = writeln!(out, "{family}_count{{{labels}}} {}", self.count);
        let _ = writeln!(out, "{family}_sum{{{labels}}} {}", self.sum);
        let mut cumulative = 0;
        for ((_, bound), count) in BUCKETS.iter().zip(self.bins) {
            cumulative += count;
            let _ = writeln!(
                out,
                r#"{family}_bucket{{{labels},le="{bound}"}} {cumulative}"#
            );
        }
        let _ = writeln!(
            out,
            r#"{family}_bucket{{{labels},le="+Inf"}} {}"#,
            self.count
        );
    }
}

struct Rate {
    updated: Instant,
    requests: Bucket,
    excess: Bucket,
    cooldown: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Decision {
    Allow,
    Reject,
    Close,
}

#[derive(Clone)]
pub(crate) struct CloseConnection;

const PUBLIC: Limit = Limit {
    rate: 2.0,
    burst: 5.0,
};

impl Rate {
    fn check(&mut self, now: Instant, limit: Limit) -> Decision {
        if self.cooldown.is_some_and(|until| now <= until) {
            return Decision::Close;
        }
        self.updated = now;
        if self.requests.consume(limit, 1.0, now) {
            return Decision::Allow;
        }
        let excess = Limit {
            rate: limit.rate * 1.5,
            burst: limit.burst * 1.5,
        };
        if !self.excess.consume(excess, 1.0, now) {
            self.cooldown = Some(now + Duration::from_secs(15));
        }
        Decision::Reject
    }
}

impl Samples {
    fn check_peer(&mut self, peer: IpAddr, now: Instant, limit: Limit) -> Decision {
        const MAX_PEERS: usize = 4000;
        let peer = peer.to_canonical();
        if self.peers.len() == MAX_PEERS
            && !self.peers.contains_key(&peer)
            && let Some(oldest) = self
                .peers
                .iter()
                .min_by_key(|(_, entry)| entry.updated)
                .map(|(ip, _)| *ip)
        {
            self.peers.remove(&oldest);
        }
        let entry = self.peers.entry(peer).or_insert(Rate {
            updated: now,
            requests: Bucket::default(),
            excess: Bucket::default(),
            cooldown: None,
        });
        entry.check(now, limit)
    }
}

impl Counters {
    fn format(&self) -> String {
        let mut text =
            String::from("# HELP tickTime Time spent on server ticks\n# TYPE tickTime histogram\n");
        for (name, histogram) in LOOPS.iter().zip(&self.ticks) {
            if histogram.count != 0 {
                histogram.format(&mut text, "tickTime", "name", name);
            }
        }
        if self.ticks[Loop::Main as usize].count != 0 && !self.resources.is_empty() {
            text.push_str("# HELP resourceTickTime Time spent on scheduled Lua resource work\n# TYPE resourceTickTime histogram\n");
            for (resource, histogram) in &self.resources {
                histogram.format(&mut text, "resourceTickTime", "resource", resource);
            }
        }
        text
    }
}

impl Metrics {
    fn lock(&self) -> MutexGuard<'_, Samples> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn observe_loop(&self, loop_name: Loop, duration: Duration) {
        self.lock().counters.ticks[loop_name as usize].observe(duration);
    }

    pub(crate) fn observe_resource(&self, resource: &str, duration: Duration) {
        let mut samples = self.lock();
        if let Some(histogram) = samples.counters.resources.get_mut(resource) {
            histogram.observe(duration);
        } else {
            let mut histogram = Histogram::default();
            histogram.observe(duration);
            samples
                .counters
                .resources
                .insert(resource.to_owned(), histogram);
        }
    }

    pub(crate) fn remove_resource(&self, name: &str) {
        self.lock().counters.resources.remove(name);
    }
}

pub(crate) fn serve(state: &SharedStartupState, peer: IpAddr, headers: &HeaderMap) -> Response {
    let (exempt, metrics, limit) = {
        let state = StartupState::read(state);
        let Ok(authenticated) = state.perf_credentials.authenticate(headers) else {
            return (StatusCode::UNAUTHORIZED, "Unauthorized.").into_response();
        };
        let limit = PUBLIC.with_convars(
            &state,
            b"rateLimiter_http_perf_rate",
            b"rateLimiter_http_perf_burst",
        );
        let limit = if limit.rate > 0.01 && limit.burst > 0.01 {
            limit
        } else {
            PUBLIC
        };
        (
            authenticated || state.is_status_proxy(peer.to_canonical()),
            state.metrics.clone(),
            limit,
        )
    };
    let mut samples = metrics.lock();
    if !exempt {
        match samples.check_peer(peer, Instant::now(), limit) {
            Decision::Allow => {}
            Decision::Reject => {
                return (StatusCode::TOO_MANY_REQUESTS, "Rate limit exceeded.").into_response();
            }
            Decision::Close => {
                return (
                    axum::Extension(CloseConnection),
                    StatusCode::TOO_MANY_REQUESTS,
                )
                    .into_response();
            }
        }
    }
    let snapshot = samples.counters.clone();
    drop(samples);
    ([(header::CONTENT_TYPE, "text/plain")], snapshot.format()).into_response()
}

#[cfg(test)]
#[path = "peer_eviction_probe.rs"]
pub(crate) mod peer_eviction_probe;

#[cfg(test)]
mod tests {
    use super::*;
    use peer_eviction_probe::{Probe, address};

    #[test]
    #[ignore = "release performance probe"]
    fn profile_peer_eviction_metrics() {
        let state = StartupState::new(&crate::config::ServerConfig::default());
        let metrics = StartupState::read(&state).metrics.clone();
        let mut probe = Probe::new();
        for (ip, now) in probe.requests() {
            let mut samples = metrics.lock();
            let start = Instant::now();
            probe.prepare(&mut samples.peers, ip, |rate| rate.updated);
            let decision = samples.check_peer(ip, now, PUBLIC);
            probe.record(ip, now);
            let elapsed = start.elapsed();
            drop(samples);
            assert_eq!(decision, Decision::Allow);
            probe.measure(elapsed);
        }
        probe.verify("metrics", &metrics.lock().peers);
        StartupState::write(&state).set_convar(b"rateLimiter_http_perf_rate", b"0.02");
        let headers = HeaderMap::new();
        for expected in [200, 200, 200, 429] {
            assert_eq!(serve(&state, address(0), &headers).status(), expected);
        }
    }

    #[test]
    fn publishes_the_first_resource_sample_with_the_completed_main_tick() {
        let metrics = Metrics::default();
        metrics.observe_loop(Loop::Network, Duration::from_millis(1));
        metrics.observe_resource("probe", Duration::from_millis(2));
        let pending = metrics.lock().counters.format();
        assert!(pending.contains(r#"tickTime_count{name="svNetwork"} 1"#));
        assert!(!pending.contains("resourceTickTime"));
        metrics.observe_loop(Loop::Main, Duration::from_millis(3));
        let published = metrics.lock().counters.format();
        assert!(published.contains(r#"tickTime_bucket{name="svMain",le="+Inf"} 1"#));
        assert!(published.contains(r#"resourceTickTime_count{resource="probe"} 1"#));
        metrics.remove_resource("probe");
        assert!(
            !metrics
                .lock()
                .counters
                .format()
                .contains("resourceTickTime")
        );
    }

    #[test]
    #[ignore = "release performance probe"]
    fn p2_profile_metrics() {
        let state = StartupState::new(&crate::config::ServerConfig::default());
        let metrics = StartupState::read(&state).metrics.clone();
        for i in 0..384 {
            metrics.observe_resource(&format!("resource_{i}"), Duration::from_micros(450));
        }
        let addr = IpAddr::from([127, 0, 0, 1]);
        let mut waits = Vec::new();
        std::thread::scope(|scope| {
            let (request, work) = std::sync::mpsc::sync_channel(0);
            let (ack, started) = std::sync::mpsc::sync_channel(0);
            scope.spawn(move || {
                for () in work {
                    ack.send(()).unwrap();
                    let response = serve(&state, addr, &HeaderMap::new());
                    assert_eq!(response.status(), StatusCode::OK);
                }
            });
            for _ in 0..65 {
                request.send(()).unwrap();
                started.recv().unwrap();
                let ready = Instant::now() + Duration::from_micros(100);
                while Instant::now() < ready {
                    std::hint::spin_loop();
                }
                let start = Instant::now();
                metrics.observe_loop(Loop::Sync, Duration::from_millis(1));
                waits.push(start.elapsed().as_nanos() as u64);
            }
        });
        crate::performance::report("scrape_tick", waits, 65);
    }

    #[test]
    fn public_rate_is_per_peer_and_refills() {
        let mut samples = Samples::default();
        let now = Instant::now();
        let first = IpAddr::from([192, 0, 2, 1]);
        let second = IpAddr::from([192, 0, 2, 2]);
        for _ in 0..5 {
            assert_eq!(samples.check_peer(first, now, PUBLIC), Decision::Allow);
        }
        assert_eq!(samples.check_peer(first, now, PUBLIC), Decision::Reject);
        assert_eq!(samples.check_peer(second, now, PUBLIC), Decision::Allow);
        assert_eq!(
            samples.check_peer(first, now + Duration::from_millis(499), PUBLIC),
            Decision::Reject
        );
        assert_eq!(
            samples.check_peer(first, now + Duration::from_millis(501), PUBLIC),
            Decision::Allow
        );
    }

    #[test]
    fn metrics_cooldown_does_not_extend_on_retry() {
        let mut samples = Samples::default();
        let now = Instant::now();
        let peer = IpAddr::from([203, 0, 113, 1]);
        for _ in 0..5 {
            assert_eq!(samples.check_peer(peer, now, PUBLIC), Decision::Allow);
        }
        for _ in 0..8 {
            assert_eq!(samples.check_peer(peer, now, PUBLIC), Decision::Reject);
        }
        for seconds in [0, 10, 15] {
            assert_eq!(
                samples.check_peer(peer, now + Duration::from_secs(seconds), PUBLIC),
                Decision::Close
            );
        }
        assert_eq!(
            samples.check_peer(peer, now + Duration::from_secs(16), PUBLIC),
            Decision::Allow
        );
    }
}
