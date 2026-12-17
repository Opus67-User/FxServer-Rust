use std::{
    collections::{BTreeSet, HashMap},
    net::IpAddr,
    time::{Duration, Instant},
};

pub(crate) fn address(i: u16) -> IpAddr {
    let [high, low] = i.to_be_bytes();
    IpAddr::from([198, 18, high, low])
}

pub(crate) struct Probe {
    pub(crate) ordered: bool,
    index: BTreeSet<(Instant, IpAddr)>,
    times: Vec<u64>,
}

impl Probe {
    pub(crate) fn new() -> Self {
        Self {
            ordered: std::env::var_os("FX_TEST_ORDERED_EVICTION").is_some(),
            index: BTreeSet::new(),
            times: Vec::with_capacity(6000),
        }
    }

    pub(crate) fn requests(&self) -> impl Iterator<Item = (IpAddr, Instant)> + use<> {
        let start = Instant::now() - Duration::from_millis(10);
        (0..4000)
            .chain(0..1000)
            .chain(4000..5000)
            .enumerate()
            .map(move |(step, i)| (address(i), start + Duration::from_micros(step as u64)))
    }

    pub(crate) fn prepare<T>(
        &mut self,
        peers: &mut HashMap<IpAddr, T>,
        ip: IpAddr,
        updated: impl Fn(&T) -> Instant,
    ) {
        if !self.ordered {
            return;
        }
        if let Some(peer) = peers.get(&ip) {
            assert!(self.index.remove(&(updated(peer), ip)));
        } else if peers.len() == 4000 {
            let &(time, mut oldest) = self.index.first().unwrap();
            if self.index.iter().nth(1).is_some_and(|next| next.0 == time) {
                oldest = *peers
                    .iter()
                    .find(|(_, peer)| updated(peer) == time)
                    .unwrap()
                    .0;
            }
            assert!(self.index.remove(&(time, oldest)));
            assert!(peers.remove(&oldest).is_some());
        }
    }

    pub(crate) fn record(&mut self, ip: IpAddr, now: Instant) {
        if self.ordered {
            assert!(self.index.insert((now, ip)));
        }
    }

    pub(crate) fn measure(&mut self, elapsed: Duration) {
        self.times.push(elapsed.as_nanos() as u64);
    }

    pub(crate) fn verify<T>(&self, name: &str, peers: &HashMap<IpAddr, T>) {
        assert_eq!(peers.len(), 4000);
        for i in 0..5000 {
            assert_eq!(peers.contains_key(&address(i)), !(1000..2000).contains(&i));
        }
        let mode = if self.ordered { "ordered" } else { "scan" };
        for (phase, samples) in [
            ("fill", &self.times[..4000]),
            ("refresh", &self.times[4000..5000]),
            ("evict", &self.times[5000..]),
        ] {
            crate::performance::report(
                &format!("{name}_{mode}_{phase}"),
                samples.to_vec(),
                samples.iter().sum(),
            );
        }
    }
}

#[test]
fn ordered_eviction_preserves_scan_order_for_equal_timestamps() {
    let now = Instant::now();
    let mut peers: HashMap<_, _> = (0..4000).map(|i| (address(i), now)).collect();
    let mut probe = Probe::new();
    probe.ordered = true;
    for &ip in peers.keys() {
        probe.record(ip, now);
    }
    for i in 4000..5000 {
        let ip = address(i);
        let oldest = *peers.iter().min_by_key(|(_, time)| **time).unwrap().0;
        probe.prepare(&mut peers, ip, |time| *time);
        assert!(!peers.contains_key(&oldest));
        assert!(!probe.index.contains(&(now, oldest)));
        let later = now + Duration::from_secs(1);
        peers.insert(ip, later);
        probe.record(ip, later);
    }
    assert_eq!(peers.len(), probe.index.len());
}
