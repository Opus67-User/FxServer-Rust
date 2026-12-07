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
    EntityRpc(EntityRpc),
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
}

impl EntityRpcOperation {
    pub(super) fn encode(self, resource: u32, context: u32) -> Vec<u8> {
        let hash: u64 = match self {
            Self::Coordinates(..) => 0x0684_3da7_060a_026b,
            Self::Heading(_) => 0x8e25_30aa_8ada_980e,
            Self::Rotation(..) => 0x8524_a8b0_171d_5e07,
            Self::Velocity(_) => 0x1c99_bb7b_6e96_d16f,
            Self::Freeze(_) => 0x428c_a6db_d109_4446,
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
        }
        data
    }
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
    pub(super) fn consume(&mut self, name: &[u8], payload: &[u8]) -> bool {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last).as_secs_f64();
        self.last = now;
        self.events = (self.events + elapsed * 50.0).min(200.0);
        self.bytes = (self.bytes + elapsed * (128 * 1024) as f64).min(MAX_EVENT_PAYLOAD as f64);
        let length = (name.len() + payload.len()) as f64;
        if self.events < 1.0 || self.bytes < length {
            return false;
        }
        self.events -= 1.0;
        self.bytes -= length;
        true
    }
}
