use std::{
    collections::HashSet,
    sync::{Arc, Mutex, Weak, mpsc},
    time::{Duration, Instant},
};

use curl::easy::{Easy, List};
use serde::Deserialize;

#[derive(Default)]
pub(crate) struct Secret(pub(crate) zeroize::Zeroizing<String>);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TebexSecret")
    }
}

#[derive(Default)]
struct Packages {
    pending: bool,
    updated: Option<Instant>,
    skus: HashSet<i32>,
}

#[derive(Clone, Default)]
pub(super) struct Account(Arc<Mutex<Packages>>);

struct Request {
    user: i32,
    account: Weak<Mutex<Packages>>,
}

#[derive(Clone)]
pub(super) struct Service(mpsc::SyncSender<Request>);

impl Service {
    pub(super) fn configured(secret: &Secret) -> anyhow::Result<Option<Self>> {
        if secret.0.is_empty() {
            return Ok(None);
        }
        anyhow::ensure!(
            secret.0.bytes().all(|b| b.is_ascii_graphic()),
            "invalid sv_tebexSecret"
        );
        let secret = secret.0.clone();
        Ok(Some(Self::start(move |user| {
            fetch("https://plugin.tebex.io", user, &secret)
        })?))
    }

    pub(super) fn start(
        fetch: impl Fn(i32) -> Option<HashSet<i32>> + Send + 'static,
    ) -> std::io::Result<Self> {
        let (sender, receiver) = mpsc::sync_channel::<Request>(128);
        std::thread::Builder::new()
            .name("tebex".into())
            .spawn(move || {
                for request in receiver {
                    if request.account.strong_count() == 0 {
                        continue;
                    }
                    let result = fetch(request.user);
                    if let Some(account) = request.account.upgrade() {
                        let mut data = account.lock().unwrap();
                        data.pending = false;
                        if let Some(skus) = result {
                            data.skus = skus;
                            data.updated = Some(Instant::now());
                        }
                    }
                }
            })?;
        Ok(Self(sender))
    }
}

impl Account {
    pub(super) fn load(&self, service: &Service, identifiers: &[String], now: Instant) -> bool {
        let Some(user) = identifiers.iter().find_map(|id| {
            id.strip_prefix("fivem:")?
                .parse::<i32>()
                .ok()
                .filter(|id| *id > 0)
        }) else {
            return false;
        };
        let mut data = self.0.lock().unwrap();
        if data
            .updated
            .is_some_and(|then| now.saturating_duration_since(then) < Duration::from_secs(10))
        {
            return true;
        }
        if !data.pending
            && service
                .0
                .try_send(Request {
                    user,
                    account: Arc::downgrade(&self.0),
                })
                .is_ok()
        {
            data.pending = true;
            data.updated = None;
        }
        data.updated.is_some()
    }

    pub(super) fn loaded(&self) -> bool {
        self.0.lock().unwrap().updated.is_some()
    }

    pub(super) fn owns(&self, sku: i32) -> bool {
        self.0.lock().unwrap().skus.contains(&sku)
    }
}

#[derive(Deserialize)]
struct Entry {
    package: Option<Package>,
}

#[derive(Deserialize)]
struct Package {
    id: i32,
}

fn fetch(endpoint: &str, user: i32, secret: &str) -> Option<HashSet<i32>> {
    let mut request = Easy::new();
    request
        .url(&format!("{endpoint}/player/{user}/packages"))
        .ok()?;
    request.timeout(Duration::from_secs(10)).ok()?;
    request.follow_location(false).ok()?;
    let mut headers = List::new();
    headers.append(&format!("X-Tebex-Secret: {secret}")).ok()?;
    request.http_headers(headers).ok()?;
    let mut body = Vec::new();
    {
        let mut transfer = request.transfer();
        transfer
            .write_function(|chunk| {
                if body.len() + chunk.len() > 1024 * 1024 {
                    return Ok(0);
                }
                body.extend_from_slice(chunk);
                Ok(chunk.len())
            })
            .ok()?;
        transfer.perform().ok()?;
    }
    if request.response_code().ok()? != 200 {
        return None;
    }
    let entries: Vec<Entry> = serde_json::from_slice(&body).ok()?;
    Some(
        entries
            .into_iter()
            .filter_map(|entry| Some(entry.package?.id))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    #[test]
    fn commerce_failed_refresh_preserves_skus_and_allows_immediate_retry() -> anyhow::Result<()> {
        let account = Account::default();
        let ids = ["fivem:123".to_owned()];
        let updated = Instant::now();
        {
            let mut data = account.0.lock().unwrap();
            data.updated = Some(updated);
            data.skus.insert(42);
        }
        let retry = std::cell::Cell::new(false);
        let service = Service::start(move |_| retry.replace(true).then(|| HashSet::from([7])))?;
        let expires = updated + Duration::from_secs(10);
        assert!(account.load(&service, &ids, expires - Duration::from_millis(1)));
        for success in [false, true] {
            assert!(!account.load(&service, &ids, expires));
            let deadline = Instant::now() + Duration::from_secs(5);
            while account.0.lock().unwrap().pending {
                anyhow::ensure!(Instant::now() < deadline, "package refresh timed out");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(account.loaded(), success);
            assert_eq!(account.owns(42), !success);
            assert_eq!(account.owns(7), success);
        }
        Ok(())
    }

    #[test]
    fn commerce_fetches_packages_and_replaces_the_cache_after_ten_seconds() -> anyhow::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let endpoint = format!("http://{}", listener.local_addr()?);
        let service = Service::start(move |user| fetch(&endpoint, user, "fixture"))?;
        let account = Account::default();
        let ids = ["fivem:123".to_owned()];
        let start = Instant::now();
        assert!(!account.load(&service, &["ip:127.0.0.1".into()], start));
        listener.set_nonblocking(true)?;
        for (elapsed, body) in [
            (0, r#"[{"package":{"id":42}},{"package":null}]"#),
            (11, "[]"),
        ] {
            let now = Instant::now() + Duration::from_secs(elapsed);
            assert!(!account.load(&service, &ids, now));
            assert!(!account.load(&service, &ids, now));
            assert!(!account.loaded());
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(error) => return Err(error.into()),
                }
            };
            socket.set_nonblocking(false)?;
            socket.set_read_timeout(Some(Duration::from_secs(2)))?;
            let mut lines = BufReader::new(&socket).lines();
            assert_eq!(lines.next().unwrap()?, "GET /player/123/packages HTTP/1.1");
            assert!(
                lines
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .any(|line| line == "X-Tebex-Secret: fixture")
            );
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )?;
            while !account.loaded() {
                anyhow::ensure!(Instant::now() < deadline, "package request timed out");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(account.owns(42), elapsed == 0);
            assert!(!account.owns(7));
            assert!(account.load(&service, &ids, Instant::now()));
        }
        Ok(())
    }
}
