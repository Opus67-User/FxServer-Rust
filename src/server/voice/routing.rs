use std::{collections::BTreeSet, sync::Arc};

use super::{Lease, Member, State, VoiceTarget, relay_audio};

const MAX_TARGET_CHANNELS: usize = 256;
const MAX_TARGET_SESSIONS: usize = 256;

#[derive(Default)]
pub(super) struct Whisper {
    pub(super) sessions: BTreeSet<u32>,
    pub(super) channels: BTreeSet<u32>,
    root_children: bool,
}

impl Whisper {
    fn includes(&self, receiver: &Member) -> bool {
        self.root_children
            || self.sessions.contains(&receiver.session)
            || self.channels.contains(&receiver.channel)
            || !self.channels.is_disjoint(&receiver.listeners)
    }
}

impl Lease {
    pub(super) fn voice_target(&self, request: VoiceTarget) {
        if !(1..=30).contains(&request.id) {
            return;
        }
        let mut target = Whisper::default();
        for (channel, children) in request
            .targets
            .iter()
            .filter_map(|entry| Some((entry.channel_id?, entry.children)))
            .take(MAX_TARGET_CHANNELS)
        {
            target.channels.insert(channel);
            target.root_children |= channel == 0 && children;
        }
        target.sessions.extend(
            request
                .targets
                .into_iter()
                .flat_map(|entry| entry.session)
                .take(MAX_TARGET_SESSIONS),
        );
        let mut state = self.voice.state();
        let Some(sender) = state.players.get_mut(&self.player) else {
            return;
        };
        if sender.session == self.session && sender.identity.id().is_some() {
            if target.sessions.is_empty() && target.channels.is_empty() {
                sender.targets.remove(&(request.id as u8));
            } else {
                sender.targets.insert(request.id as u8, target);
            }
        }
    }
}

impl State {
    pub(super) fn audio(&self, player: u16, session: u32, data: &[u8]) {
        let Some(sender) = self.players.get(&player) else {
            return;
        };
        if sender.session != session
            || sender.mute
            || sender.self_mute
            || sender.self_deaf
            || sender.identity.id().is_none()
        {
            return;
        }
        let Some(audio) = relay_audio(session, data) else {
            return;
        };
        if audio.target == 31 {
            let _ = sender.outgoing.try_send(audio.full);
            return;
        }
        let whisper = match audio.target {
            0 => None,
            id => {
                let Some(target) = sender.targets.get(&id) else {
                    return;
                };
                Some(target)
            }
        };
        for (&id, receiver) in &self.players {
            if id == player || receiver.self_deaf || receiver.identity.id().is_none() {
                continue;
            }
            let addressed = match whisper {
                Some(target) => target.includes(receiver),
                None => {
                    receiver.channel == sender.channel
                        || receiver.listeners.contains(&sender.channel)
                }
            };
            if addressed {
                let packet = if sender.plugin_context.is_some()
                    && sender.plugin_context == receiver.plugin_context
                {
                    &audio.full
                } else {
                    &audio.unpositioned
                };
                let _ = receiver.outgoing.try_send(Arc::clone(packet));
            }
        }
    }
}
