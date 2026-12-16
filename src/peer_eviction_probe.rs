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
            let (_, oldest) = self.index.pop_first().unwrap();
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
