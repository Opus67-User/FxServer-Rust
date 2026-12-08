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
    Connecting(ConnectionRequest),
    CardSubmission {
        source: u32,
        data: String,
    },
    PlayerJoining {
        source: u16,
        previous: u32,
    },
    Game {
        name: &'static [u8],
        arguments: Vec<u8>,
        relay: GameEventRelay,
    },
}

pub(crate) struct ConnectionRequest {
    pub(crate) source: u32,
    pub(crate) name: String,
    pub(crate) notices: mpsc::Sender<ConnectionNotice>,
    pub(crate) finish: mpsc::OwnedPermit<ConnectionNotice>,
}

pub(crate) enum ConnectionNotice {
    Frame(serde_json::Value),
    Finished(Result<serde_json::Map<String, serde_json::Value>, String>),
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
    EntityRpc(EntityRpc),
    Blip(BlipRpc),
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

pub(crate) const BLIP_HANDLE_BASE: u32 = 0x100_0000;
pub(crate) const MAX_BLIP_ENTRIES: usize = 8192;

pub(crate) struct BlipRpc {
    pub(crate) resource: u32,
    pub(crate) token: u32,
    pub(crate) operation: BlipOperation,
}

pub(crate) enum BlipOperation {
    Area([i32; 5]),
    Coordinate([i32; 3]),
    Entity(u32),
    Radius([i32; 4]),
    Sprite(i32),
    Remove,
}

impl BlipRpc {
    pub(super) fn encode(&self) -> Vec<u8> {
        let hash: u64 = match self.operation {
            BlipOperation::Area(_) => 0xce5d_0e5e_315d_b238,
            BlipOperation::Coordinate(_) => 0x5a03_9bb0_bca6_04b6,
            BlipOperation::Entity(_) => 0x5cde_92c7_02a8_fce7,
            BlipOperation::Radius(_) => 0x4681_8d79_b1f7_499a,
            BlipOperation::Sprite(_) => 0xdf73_5600_a469_6daf,
            BlipOperation::Remove => 0x86a6_5257_0e5f_25dd,
        };
        let mut data = Vec::with_capacity(36);
        data.extend(hash.to_le_bytes());
        data.extend(self.resource.to_le_bytes());
        data.extend(self.token.to_le_bytes());
        let words: &[i32] = match &self.operation {
            BlipOperation::Area(values) => values,
            BlipOperation::Coordinate(values) => values,
            BlipOperation::Radius(values) => values,
            BlipOperation::Sprite(value) => std::slice::from_ref(value),
            BlipOperation::Entity(value) => {
                data.extend(value.to_le_bytes());
                &[]
            }
            BlipOperation::Remove => &[],
        };
        data.extend(words.iter().flat_map(|word| word.to_le_bytes()));
        data
    }
}

pub(crate) struct EntityRpc {
    pub(crate) handle: i32,
    pub(crate) resource: u32,
    pub(crate) operation: EntityRpcOperation,
}

pub(crate) enum EntityRpcOperation {
    Coordinates([f32; 3], [bool; 4]),
    Heading(f32),
    Rotation([f32; 3], i32, bool),
    Velocity([f32; 3]),
    Freeze(bool),
    PedDecoration([i32; 2]),
    PedHairTint([i32; 2]),
}

impl EntityRpcOperation {
    pub(super) fn encode(self, resource: u32, context: u32) -> Vec<u8> {
        let hash: u64 = match self {
            Self::Coordinates(..) => 0x0684_3da7_060a_026b,
            Self::Heading(_) => 0x8e25_30aa_8ada_980e,
            Self::Rotation(..) => 0x8524_a8b0_171d_5e07,
            Self::Velocity(_) => 0x1c99_bb7b_6e96_d16f,
            Self::Freeze(_) => 0x428c_a6db_d109_4446,
            Self::PedDecoration(_) => 0x5f5d_1665_e352_a839,
            Self::PedHairTint(_) => 0x4cff_c654_54c9_3a49,
        };
        let mut data = Vec::with_capacity(33);
        data.extend(hash.to_le_bytes());
        data.extend(resource.to_le_bytes());
        data.extend(context.to_le_bytes());

        match self {
            Self::Coordinates(position, flags) => {
                data.extend(position.into_iter().flat_map(f32::to_le_bytes));
                data.extend(flags.map(u8::from));
            }
            Self::Heading(heading) => data.extend(heading.to_le_bytes()),
            Self::Rotation(euler, order, check) => {
                data.extend(euler.into_iter().flat_map(f32::to_le_bytes));
                data.extend(order.to_le_bytes());
                data.push(u8::from(check));
            }
            Self::Velocity(velocity) => {
                data.extend(velocity.into_iter().flat_map(f32::to_le_bytes))
            }
            Self::Freeze(frozen) => data.push(u8::from(frozen)),
            Self::PedDecoration(values) | Self::PedHairTint(values) => {
                data.extend(values.into_iter().flat_map(i32::to_le_bytes));
            }
        }
        data
    }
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
