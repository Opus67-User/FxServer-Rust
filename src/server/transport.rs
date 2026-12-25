mod host;
mod packets;
mod socket;

use std::collections::BTreeMap;

#[cfg(test)]
use anyhow::Result;
use rusty_enet::Packet;
use tokio::sync::mpsc;
#[cfg(test)]
use tokio::{net::UdpSocket, sync::watch};

use super::{
    onesync::OneSync,
    script_events::{GameEvents, ResourceChange},
    sessions::{PlayerSnapshot, Sessions},
};
use crate::{
    config::{SharedStartupState, StartupState},
    scripting::CommandRequest,
};
use packets::convar_packet;

#[cfg(test)]
use super::discovery::Discovery;

pub(super) struct Transport {
    sessions: Sessions,
    onesync: Option<OneSync>,
    script_events: Option<GameEvents>,
    commands: Option<mpsc::Sender<CommandRequest>>,
    command_output: Option<mpsc::Receiver<(PlayerSnapshot, String)>>,
    convars: Option<ReplicatedConvars>,
    resource_changes: Option<mpsc::UnboundedReceiver<ResourceChange>>,
}

impl Transport {
    pub(super) fn new(sessions: Sessions) -> Self {
        Self {
            sessions,
            onesync: None,
            script_events: None,
            commands: None,
            command_output: None,
            convars: None,
            resource_changes: None,
        }
    }

    pub(super) fn with_onesync(mut self, onesync: Option<OneSync>) -> Self {
        self.onesync = onesync;
        self
    }

    pub(super) fn with_script_events(mut self, events: Option<GameEvents>) -> Self {
        self.script_events = events;
        self
    }

    pub(super) fn with_commands(
        mut self,
        commands: mpsc::Sender<CommandRequest>,
        output: mpsc::Receiver<(PlayerSnapshot, String)>,
    ) -> Self {
        self.commands = Some(commands);
        self.command_output = Some(output);
        self
    }

    pub(super) fn with_resource_changes(
        mut self,
        changes: mpsc::UnboundedReceiver<ResourceChange>,
    ) -> Self {
        self.resource_changes = Some(changes);
        self
    }

    pub(super) fn with_convars(mut self, state: SharedStartupState) -> Self {
        self.convars = Some(ReplicatedConvars {
            state,
            revision: 0,
            sent_values: BTreeMap::new(),
        });
        self
    }

    #[cfg(test)]
    pub(super) async fn run(self, socket: UdpSocket, discovery: Discovery) -> Result<()> {
        let (_shutdown, receiver) = watch::channel(None);
        self.run_many(vec![socket], discovery, receiver, || {})
            .await
    }
}

struct ReplicatedConvars {
    state: SharedStartupState,
    revision: u64,
    sent_values: BTreeMap<String, String>,
}

impl ReplicatedConvars {
    fn changes(&mut self) -> Option<Packet> {
        let state = StartupState::read(&self.state);
        let revision = state.replication_revision();
        if self.revision == revision {
            return None;
        }
        let values = state.replicated_convars();
        drop(state);
        self.revision = revision;
        let changes: BTreeMap<_, _> = values
            .iter()
            .filter(|&(name, value)| self.sent_values.get(name) != Some(value))
            .collect();
        let packet = (!changes.is_empty()).then(|| convar_packet(&changes));
        self.sent_values = values;
        packet
    }
}

#[cfg(test)]
mod tests;
