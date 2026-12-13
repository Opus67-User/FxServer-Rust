use crate::server::event_limits::{Bucket, Limit};
use std::{sync::OnceLock, time::Instant};

use crate::config::{SharedStartupState, StartupState};

pub(in crate::server) const LEGACY: &str = "msgStateBag";
pub(in crate::server) const V2: &str = "msgStateBagV2";

const COUNT: Limit = Limit {
    rate: 75.0,
    burst: 125.0,
};
const FLOOD: Limit = Limit {
    rate: 150.0,
    burst: 175.0,
};
const SIZE: Limit = Limit {
    rate: 128.0 * 1024.0,
    burst: 256.0 * 1024.0,
};

pub(in crate::server) struct StateBagIngress {
    state: SharedStartupState,
    legacy: OnceLock<[Limit; 3]>,
    v2: OnceLock<[Limit; 3]>,
}

impl StateBagIngress {
    pub(in crate::server) fn new(state: SharedStartupState) -> Self {
        Self {
            state,
            legacy: OnceLock::new(),
            v2: OnceLock::new(),
        }
    }

    pub(in crate::server) fn check(
        &self,
        budget: &mut PeerBudget,
        legacy: bool,
        bytes: usize,
        now: Instant,
    ) -> PacketDecision {
        let state = StartupState::read(&self.state);
        if state.convar(b"sv_statebagstrictmode") == Some(b"true") {
            return PacketDecision::Ignore;
        }
        let (tokens, settings) = if legacy {
            (&mut budget.legacy, &self.legacy)
        } else {
            (&mut budget.v2, &self.v2)
        };
        let &[count, flood, size] = settings.get_or_init(|| {
            let count = COUNT.with_convars(
                &state,
                b"ratelimiter_statebag_rate",
                b"ratelimiter_statebag_burst",
            );
            let flood = FLOOD.with_convars(
                &state,
                b"ratelimiter_statebagflood_rate",
                b"ratelimiter_statebagflood_burst",
            );
            let size = SIZE.with_convars(
                &state,
                b"ratelimiter_statebagsize_rate",
                b"ratelimiter_statebagsize_burst",
            );
            [count, flood, size]
        });
        tokens.check(count, flood, size, bytes, now)
    }
}

#[derive(Default)]
pub(in crate::server) struct PeerBudget {
    legacy: Budget,
    v2: Budget,
}

#[derive(Default)]
struct Budget {
    count: Bucket,
    flood: Bucket,
    size: Bucket,
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::server) enum PacketDecision {
    Accept,
    Ignore,
    Disconnect,
}

impl Budget {
    fn check(
        &mut self,
        count: Limit,
        flood: Limit,
        size: Limit,
        bytes: usize,
        now: Instant,
    ) -> PacketDecision {
        let allowed = self.count.consume(count, 1.0, now);
        let below_flood = self.flood.consume(flood, 1.0, now);
        if !allowed {
            return if below_flood {
                PacketDecision::Ignore
            } else {
                PacketDecision::Disconnect
            };
        }
        if self.size.consume(size, bytes as f64, now) {
            PacketDecision::Accept
        } else {
            PacketDecision::Disconnect
        }
    }
}

pub(in crate::server) struct StateBagPacket<'a> {
    pub(in crate::server) name: &'a [u8],
    pub(in crate::server) key: &'a [u8],
    pub(in crate::server) value: &'a [u8],
}

impl<'a> StateBagPacket<'a> {
    pub(in crate::server) fn parse_v2(body: &'a [u8]) -> Option<Self> {
        let (name, body) = read_field(body, 128)?;
        let (key, value) = read_field(body, 1024)?;
        (1..=256 * 1024)
            .contains(&value.len())
            .then_some(Self { name, key, value })
    }
}

fn read_field(bytes: &[u8], max: usize) -> Option<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk::<2>()?;
    let length = usize::from(u16::from_le_bytes(*length));
    if !(1..=max).contains(&length) {
        return None;
    }
    rest.split_at_checked(length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ServerConfig;
    use std::time::Duration;

    #[test]
    fn limits_state_bags_per_peer_and_protocol_and_respects_live_strict_mode() {
        let state = StartupState::new(&ServerConfig::default());
        let ingress = StateBagIngress::new(state.clone());
        let mut budget = PeerBudget::default();
        let now = Instant::now();
        for _ in 0..125 {
            assert_eq!(
                ingress.check(&mut budget, false, 32, now),
                PacketDecision::Accept
            );
        }
        for _ in 125..175 {
            assert_eq!(
                ingress.check(&mut budget, false, 32, now),
                PacketDecision::Ignore
            );
        }
        assert_eq!(
            ingress.check(&mut budget, false, 32, now),
            PacketDecision::Disconnect
        );
        assert_eq!(
            ingress.check(&mut budget, true, 32, now),
            PacketDecision::Accept
        );
        assert_eq!(
            ingress.check(&mut budget, false, 32, now + Duration::from_secs(1)),
            PacketDecision::Accept
        );
        StartupState::write(&state).set_convar(b"sv_stateBagStrictMode", b"TRUE");
        let mut peer = PeerBudget::default();
        assert_eq!(
            ingress.check(&mut peer, true, 32, now),
            PacketDecision::Ignore
        );
        assert_eq!(
            ingress.check(&mut peer, false, 32, now),
            PacketDecision::Ignore
        );
        StartupState::write(&state).set_convar(b"sv_stateBagStrictMode", b"0");
        StartupState::write(&state).set_convar(b"rateLimiter_stateBagSize_burst", b"64");
        assert_eq!(
            ingress.check(&mut peer, false, 65, now),
            PacketDecision::Accept
        );
        let ingress = StateBagIngress::new(state);
        let mut peer = PeerBudget::default();
        assert_eq!(
            ingress.check(&mut peer, false, 64, now),
            PacketDecision::Accept
        );
        assert_eq!(
            ingress.check(&mut peer, false, 1, now),
            PacketDecision::Disconnect
        );
    }

    #[test]
    fn state_bag_limits_are_initialized_once_per_protocol_across_peers() {
        let state = StartupState::new(&ServerConfig::default());
        let ingress = StateBagIngress::new(state.clone());
        let now = Instant::now();
        let mut owner = PeerBudget::default();
        assert_eq!(
            ingress.check(&mut owner, false, 32, now),
            PacketDecision::Accept
        );
        StartupState::write(&state).set_convar(b"rateLimiter_stateBag_burst", b"10");
        let mut other = PeerBudget::default();
        for _ in 0..100 {
            assert_eq!(
                ingress.check(&mut other, false, 32, now),
                PacketDecision::Accept
            );
        }
        for _ in 0..10 {
            assert_eq!(
                ingress.check(&mut other, true, 32, now),
                PacketDecision::Accept
            );
        }
        assert_eq!(
            ingress.check(&mut other, true, 32, now),
            PacketDecision::Ignore
        );
    }

    #[test]
    fn parses_v2_little_endian_fields_and_requires_a_complete_value() {
        let body = b"\x08\x00player:1\x03\x00key\xc4\x03a\x00b";
        let packet = StateBagPacket::parse_v2(body).unwrap();
        assert_eq!(
            (packet.name, packet.key, packet.value),
            (&b"player:1"[..], &b"key"[..], &b"\xc4\x03a\x00b"[..])
        );
        assert!(StateBagPacket::parse_v2(&body[..15]).is_none());
        assert!(StateBagPacket::parse_v2(b"\x00\x08player:1\x03\x00key\xc0").is_none());
        assert!(StateBagPacket::parse_v2(b"\x01\x00x\x00\x00\xc0").is_none());
    }
}
