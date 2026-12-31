use std::net::{IpAddr, SocketAddr};

use super::{
    BAN_LIST, Ban, BanList, Connection, Lease, PlayerSnapshot, Reject, USER_REMOVE, USER_STATE,
    UserRemove, UserState, Voice, encode, invalid_player,
    listener::split_player,
    protocol::{Authenticate, Packet, Version},
};
use crate::{
    config::{StartupState, console_decimal},
    server::Sessions,
};

const CHANNEL: &str = "voip-server-mumble";
const FIRST_EXTERNAL: u32 = 0x1_0000;
const MAX_NAME: usize = 128;
const MAX_MEMBERS: usize = 2048;
const MAX_BANS: usize = 1024;

const WARNING: i32 = 1;
pub(super) const INFO: i32 = 2;
pub(super) const DEBUG: i32 = 3;

pub(super) enum Identity {
    Player(PlayerSnapshot),
    External,
}

impl Identity {
    pub(super) fn active(&self) -> bool {
        match self {
            Self::Player(player) => player.id().is_some(),
            Self::External => true,
        }
    }

    pub(super) fn key(&self, session: u32) -> u32 {
        match self {
            Self::Player(player) => player.net_id().into(),
            Self::External => FIRST_EXTERNAL.saturating_add(session),
        }
    }
}

pub(super) struct Slot {
    voice: Voice,
    address: IpAddr,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut state = self.voice.state();
        if let Some(count) = state.connections.get_mut(&self.address) {
            *count -= 1;
            if *count == 0 {
                state.connections.remove(&self.address);
            }
        }
    }
}

fn mapped(address: IpAddr) -> [u8; 16] {
    match address.to_canonical() {
        IpAddr::V4(address) => address.to_ipv6_mapped().octets(),
        IpAddr::V6(address) => address.octets(),
    }
}

fn covers(ban: &Ban, address: IpAddr) -> bool {
    let address = mapped(address);
    let Ok(banned) = <[u8; 16]>::try_from(ban.address.as_slice()) else {
        return false;
    };
    let short = ban.mask <= 32 && banned.starts_with(&mapped([0, 0, 0, 0].into())[..12]);
    let bits = if short { 96 + ban.mask } else { ban.mask }.min(128);
    let mask = u128::MAX.checked_shl(128 - bits).unwrap_or_default();
    u128::from_be_bytes(banned) & mask == u128::from_be_bytes(address) & mask
}

fn reject(kind: u32, reason: impl Into<String>) -> Reject {
    Reject {
        kind,
        reason: reason.into(),
    }
}

impl Voice {
    pub(in crate::server) fn new(settings: crate::config::SharedStartupState) -> Self {
        Self {
            settings: Some(settings),
            ..Self::default()
        }
    }

    fn setting<T>(&self, read: impl FnOnce(&StartupState) -> Option<T>) -> Option<T> {
        read(&StartupState::read(self.settings.as_ref()?))
    }

    fn number(&self, name: &[u8]) -> Option<i32> {
        self.setting(|state| console_decimal(state.convar(name)?))
    }

    pub(super) fn log(&self, level: i32, text: impl FnOnce() -> String) {
        if self.number(b"mumble_loglevel").unwrap_or_default() >= level {
            let label = match level {
                WARNING => "WARN",
                INFO => "INFO",
                _ => "DEBUG",
            };
            crate::console::line(CHANNEL, format_args!("{label}: {}", text()), false);
        }
    }

    pub(super) fn open_connection(&self, address: IpAddr) -> Option<Slot> {
        let address = address.to_canonical();
        let limit = self
            .number(b"mumble_maxclientsperip")
            .map_or(usize::MAX, |limit| limit.max(0) as usize);
        let mut state = self.state();
        let count = state.connections.entry(address).or_default();
        if *count > 0 && *count >= limit {
            drop(state);
            crate::console::line(
                CHANNEL,
                format_args!(
                    "IP {address} already has {limit} Mumble connections active, rejecting client. This limit can be changed using the mumble_maxClientsPerIP ConVar."
                ),
                false,
            );
            return None;
        }
        *count += 1;
        Some(Slot {
            voice: self.clone(),
            address,
        })
    }

    pub(super) fn log_in(
        &self,
        sessions: &Sessions,
        address: SocketAddr,
        version: &Version,
        login: Authenticate,
    ) -> Result<Connection, Reject> {
        let ip = address.ip();
        if self.state().bans.iter().any(|ban| covers(ban, ip)) {
            return Err(reject(0, "You were banned from the server"));
        }
        let embedded =
            version.release == "CitizenFX Client" && version.os_version == "Cfx/Embedded";
        let external = self
            .setting(|state| {
                state
                    .convar(b"mumble_allowexternalconnections")
                    .map(<[u8]>::to_vec)
            })
            .is_some_and(|value| value == b"true");
        if !login.opus || !(embedded || external) {
            return Err(reject(
                1,
                "Voice requires the embedded CitizenFX Opus client",
            ));
        }
        let player = split_player(&login.username)
            .filter(|_| embedded)
            .and_then(|(player, name)| sessions.voice_snapshot(player, ip, name));
        let identity = match player {
            Some(player) => Identity::Player(player),
            None if external => {
                self.check_external_name(&login.username)?;
                Identity::External
            }
            None => return Err(invalid_player()),
        };
        let password = self.setting(|state| Some(state.voice_admin_password));
        let admin = password
            .filter(|password| password.enabled())
            .is_some_and(|password| login.tokens.iter().any(|token| password.matches(token)));
        if admin {
            self.log(INFO, || format!("User provided admin password - {address}"));
        }
        self.connect(identity, login.username, ip, admin)
    }

    fn check_external_name(&self, name: &str) -> Result<(), Reject> {
        let looks_like_player = name.strip_prefix('[').is_some_and(|rest| {
            rest.trim_start()
                .starts_with(|digit: char| digit.is_ascii_digit())
        });
        if name.trim().is_empty()
            || name.len() >= MAX_NAME
            || name.contains(char::is_control)
            || looks_like_player
        {
            return Err(reject(2, "Invalid username"));
        }
        let slots = self.number(b"sv_maxclients").unwrap_or(1).max(1) as usize;
        let limit = MAX_MEMBERS.min(slots * 2);
        let state = self.state();
        if state.players.values().any(|member| member.name == name) {
            return Err(reject(5, "Username already in use"));
        }
        if state.players.len() >= limit {
            let reason = format!("Server is full (max {limit} users)");
            return Err(reject(6, reason));
        }
        Ok(())
    }
}

impl Lease {
    pub(super) fn describe(&self, address: SocketAddr) -> String {
        let state = self.voice.state();
        let name = state
            .players
            .get(&self.player)
            .map_or("", |member| member.name.as_str());
        format!("[{}] {name}@{address}", self.session)
    }

    pub(super) fn admin(&self) -> bool {
        self.voice
            .state()
            .players
            .get(&self.player)
            .is_some_and(|member| member.session == self.session && member.admin)
    }

    pub(super) fn administer(&self, update: UserState) {
        if !self.admin() {
            return;
        }
        let mut state = self.voice.state();
        let state = &mut *state;
        let channel = update
            .channel_id
            .filter(|id| *id == 0 || state.channels.contains_key(id));
        let Some(target) = state
            .players
            .values_mut()
            .find(|member| Some(member.session) == update.session && member.identity.active())
        else {
            return;
        };
        let previous = target.channel;
        let mut change = UserState {
            session: update.session,
            actor: Some(self.session),
            channel_id: channel,
            mute: update.mute,
            deaf: update.deaf,
            ..Default::default()
        };
        if change.deaf == Some(true) {
            change.mute = Some(true);
        } else if change.mute == Some(false) {
            change.deaf = Some(false);
        }
        target.deaf = change.deaf.unwrap_or(target.deaf);
        target.mute = change.mute.unwrap_or(target.mute);
        if let Some(channel) = channel {
            target.channel = channel;
            if target.listeners.remove(&channel) {
                change.listening_channel_remove.push(channel);
            }
        }
        state.broadcast(&encode(USER_STATE, change));
        state.remove_empty_channel(previous);
    }

    pub(super) fn kick(&self, request: UserRemove) {
        if !self.admin() {
            return;
        }
        let mut state = self.voice.state();
        let target = state
            .players
            .iter()
            .find(|(_, member)| member.session == request.session)
            .map(|(&id, member)| (id, member.media.ip, member.name.clone()));
        let Some((id, address, name)) = target else {
            drop(state);
            self.voice.log(WARNING, || {
                format!("Client with sessionId {} not found", request.session)
            });
            return;
        };
        let reason = request.reason.clone().unwrap_or_default();
        let ban = request.ban == Some(true);
        if ban && state.bans.len() < MAX_BANS {
            state.bans.push(Ban {
                address: mapped(address).to_vec(),
                mask: 128,
                name: Some(name.clone()),
                reason: Some(reason.clone()),
            });
        }
        state.broadcast(&encode(
            USER_REMOVE,
            UserRemove {
                actor: Some(self.session),
                ..request
            },
        ));
        state.remove(id);
        drop(state);
        self.voice.log(INFO, || {
            let action = if ban { "kickbanned" } else { "kicked" };
            format!("User {action}. Reason: '{reason}' - {name}@{address}")
        });
    }

    pub(super) fn bans(&self, request: BanList) -> Option<Packet> {
        if !self.admin() {
            return None;
        }
        let mut state = self.voice.state();
        if request.query == Some(true) {
            let bans = state.bans.clone();
            return Some(encode(BAN_LIST, BanList { bans, query: None }));
        }
        state.bans = request.bans;
        state.bans.truncate(MAX_BANS);
        None
    }
}

#[cfg(test)]
mod tests;
