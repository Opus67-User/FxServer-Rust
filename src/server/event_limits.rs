use crate::config::StartupState;
use std::time::Instant;

#[derive(Clone, Copy)]
pub(crate) struct Limit {
    pub(crate) rate: f64,
    pub(crate) burst: f64,
}

impl Limit {
    pub(crate) fn with_convars(self, state: &StartupState, rate: &[u8], burst: &[u8]) -> Self {
        let setting = |name| {
            std::str::from_utf8(state.convar(name)?)
                .ok()?
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && *value >= 0.0)
        };
        Self {
            rate: setting(rate).unwrap_or(self.rate),
            burst: setting(burst).unwrap_or(self.burst),
        }
    }
}

#[derive(Default)]
pub(crate) struct Bucket(Option<(f64, Instant)>);

impl Bucket {
    pub(crate) fn consume(&mut self, limit: Limit, cost: f64, now: Instant) -> bool {
        let tokens = self.0.map_or(limit.burst, |(tokens, updated)| {
            (tokens + now.saturating_duration_since(updated).as_secs_f64() * limit.rate)
                .min(limit.burst)
        });
        let allowed = tokens >= cost;
        self.0 = Some((if allowed { tokens - cost } else { tokens }, now));
        allowed
    }
}
