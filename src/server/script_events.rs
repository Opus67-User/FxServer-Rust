use std::time::Instant;

use tokio::sync::mpsc;

pub(crate) const MAX_EVENT_NAME: usize = 1024;
pub(crate) const MAX_EVENT_PAYLOAD: usize = 384 * 1024;

pub(crate) struct ClientEvent {
    pub(crate) source: u16,
    pub(crate) name: Vec<u8>,
    pub(crate) payload: Vec<u8>,
}

pub(crate) enum ServerEvent {
    Resource {
        target: Option<u16>,
        name: Vec<u8>,
        payload: Vec<u8>,
    },
    CreateVehicle {
        target: u16,
        resource: u32,
        token: u32,
        model: u32,
        transform: [f32; 4],
        networked: bool,
        mission: bool,
    },
}

pub(super) struct GameEvents {
    pub(super) incoming: mpsc::Sender<ClientEvent>,
    pub(super) outgoing: mpsc::Receiver<ServerEvent>,
}

pub(super) fn split_client_event(body: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = body.split_first_chunk::<2>()?;
    let (name, payload) = rest.split_at_checked(usize::from(u16::from_le_bytes(*length)))?;
    let name = name.strip_suffix(&[0])?;
    (!name.is_empty()
        && name.len() <= MAX_EVENT_NAME
        && !name.contains(&0)
        && payload.len() <= MAX_EVENT_PAYLOAD)
        .then_some((name, payload))
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ResourceEventDecision {
    Accept,
    Throttle,
    Flood,
    ByteLimit,
}

pub(super) struct EventBudget {
    last: Instant,
    events: f64,
    overflow: f64,
    bytes: f64,
}

impl Default for EventBudget {
    fn default() -> Self {
        Self {
            last: Instant::now(),
            events: 200.0,
            overflow: 300.0,
            bytes: MAX_EVENT_PAYLOAD as f64,
        }
    }
}

impl EventBudget {
    pub(super) fn consume(&mut self, now: Instant, length: usize) -> ResourceEventDecision {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.events = (self.events + elapsed * 50.0).min(200.0);
        self.overflow = (self.overflow + elapsed * 75.0).min(300.0);
        self.bytes = (self.bytes + elapsed * (128 * 1024) as f64).min(MAX_EVENT_PAYLOAD as f64);
        if self.events < 1.0 {
            if self.overflow < 1.0 {
                return ResourceEventDecision::Flood;
            }
            self.overflow -= 1.0;
            return ResourceEventDecision::Throttle;
        }
        self.events -= 1.0;
        let length = length as f64;
        if self.bytes < length {
            return ResourceEventDecision::ByteLimit;
        }
        self.bytes -= length;
        ResourceEventDecision::Accept
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn distinguishes_resource_event_throttling_flood_and_size_rejection() {
        let mut budget = EventBudget::default();
        let now = budget.last;
        for _ in 0..200 {
            assert_eq!(budget.consume(now, 4), ResourceEventDecision::Accept);
        }
        for _ in 0..300 {
            assert_eq!(budget.consume(now, 4), ResourceEventDecision::Throttle);
        }
        assert_eq!(budget.consume(now, 4), ResourceEventDecision::Flood);
        let refill = now + Duration::from_secs(1);
        assert_eq!(budget.consume(refill, 4), ResourceEventDecision::Accept);

        let mut budget = EventBudget::default();
        let now = budget.last;
        assert_eq!(
            budget.consume(now, MAX_EVENT_PAYLOAD),
            ResourceEventDecision::Accept
        );
        assert_eq!(budget.consume(now, 4), ResourceEventDecision::ByteLimit);
        assert_eq!(budget.events, 198.0);
        assert_eq!(budget.overflow, 300.0);
        assert_eq!(
            budget.consume(now + Duration::from_secs(1), 4),
            ResourceEventDecision::Accept
        );
    }
}
