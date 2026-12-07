use std::time::Instant;

use tokio::sync::mpsc;

use crate::config::SharedStartupState;

use super::PlayerSnapshot;

pub(crate) const MAX_EVENT_NAME: usize = 1024;
pub(crate) const MAX_EVENT_PAYLOAD: usize = 384 * 1024;
pub(crate) const MAX_LATENT_EVENT_PAYLOAD: usize = 1024 * 1024;

pub(crate) struct ClientEvent {
    pub(crate) source: u16,
    pub(crate) name: Vec<u8>,
    pub(crate) payload: Vec<u8>,
}

pub(crate) enum IncomingEvent {
    Resource(ClientEvent),
    Game {
        name: &'static [u8],
        arguments: Vec<u8>,
        relay: GameEventRelay,
    },
}

pub(crate) struct GameEventRelay {
    pub(crate) source: PlayerSnapshot,
    pub(super) targets: Vec<PlayerSnapshot>,
    pub(super) name: &'static str,
    pub(super) event: Vec<u8>,
}

pub(crate) enum ServerEvent {
    RelayGame(GameEventRelay),
    Resource {
        target: Option<u16>,
        name: Vec<u8>,
        payload: Vec<u8>,
    },
    Latent {
        target: Option<u16>,
        name: Vec<u8>,
        payload: Vec<u8>,
        bps: i32,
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
    pub(super) incoming: mpsc::Sender<IncomingEvent>,
    pub(super) outgoing: mpsc::Receiver<ServerEvent>,
    pub(super) state: SharedStartupState,
}

pub(super) struct GameEventBudget {
    last: Instant,
    tokens: f64,
}

impl Default for GameEventBudget {
    fn default() -> Self {
        Self {
            last: Instant::now(),
            tokens: 300.0,
        }
    }
}

impl GameEventBudget {
    pub(super) fn consume(&mut self, now: Instant) -> bool {
        self.tokens =
            (self.tokens + now.duration_since(self.last).as_secs_f64() * 200.0).min(300.0);
        self.last = now;
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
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

pub(super) struct EventBudget {
    last: Instant,
    events: f64,
    bytes: f64,
}

impl Default for EventBudget {
    fn default() -> Self {
        Self {
            last: Instant::now(),
            events: 200.0,
            bytes: MAX_EVENT_PAYLOAD as f64,
        }
    }
}

impl EventBudget {
    pub(super) fn consume(&mut self, length: usize) -> bool {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last).as_secs_f64();
        self.last = now;
        self.events = (self.events + elapsed * 50.0).min(200.0);
        self.bytes = (self.bytes + elapsed * (128 * 1024) as f64).min(MAX_EVENT_PAYLOAD as f64);
        let length = length as f64;
        if self.events < 1.0 || self.bytes < length {
            return false;
        }
        self.events -= 1.0;
        self.bytes -= length;
        true
    }
}
