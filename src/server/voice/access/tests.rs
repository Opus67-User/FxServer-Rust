use fxserver_mumble::protocol::Message;

use super::*;
use crate::config::{PlayersToken, ServerConfig, SharedStartupState};

const ADDRESS: [u8; 4] = [203, 0, 113, 7];

struct Server {
    settings: SharedStartupState,
    sessions: Sessions,
    voice: Voice,
}

impl Server {
    fn new(convars: &[(&str, &str)]) -> Self {
        let settings = StartupState::new(&ServerConfig::default());
        {
            let mut state = StartupState::write(&settings);
            state.voice_admin_password = PlayersToken::new("secret");
            for (name, value) in convars {
                state.set_convar(name.as_bytes(), value.as_bytes());
            }
        }
        Self {
            voice: Voice::new(settings.clone()),
            sessions: Sessions::new(2),
            settings,
        }
    }

    fn log_in(&self, release: &str, name: &str, token: &str) -> Result<Connection, u32> {
        let version = Version {
            version: 0x0001_0204,
            release: release.into(),
            os_version: "Cfx/Embedded".into(),
        };
        let login = Authenticate {
            username: name.into(),
            tokens: vec![token.into()],
            opus: true,
        };
        self.voice
            .log_in(&self.sessions, (ADDRESS, 4000).into(), &version, login)
            .map_err(|reject| reject.kind)
    }
}

fn last<T: Message + Default>(connection: &mut Connection, kind: u16) -> Option<T> {
    std::iter::from_fn(|| connection.outgoing.try_recv().ok())
        .filter(|(packet, _)| packet.starts_with(&kind.to_be_bytes()))
        .filter_map(|(packet, _)| T::decode(&packet[6..]).ok())
        .last()
}

#[test]
fn other_mumble_clients_need_the_setting_and_a_free_name() {
    let server = Server::new(&[]);
    assert_eq!(server.log_in("Mumble", "Guest", "").err(), Some(1));
    assert_eq!(
        server.log_in("CitizenFX Client", "[1] Guest", "").err(),
        Some(2)
    );

    let allowed = ("mumble_allowExternalConnections", "true");
    let server = Server::new(&[allowed, ("sv_maxClients", "1")]);
    let first = server.log_in("Mumble", "Guest", "").ok();
    assert!(first.is_some());
    for (name, reason) in [("Guest", 5), ("", 2), ("[1] Player", 2), ("a\nb", 2)] {
        assert_eq!(
            server.log_in("Mumble", name, "").err(),
            Some(reason),
            "{name}"
        );
    }
    let second = server.log_in("Mumble", "Second", "").ok();
    assert!(second.is_some());
    assert_eq!(server.log_in("Mumble", "Third", "").err(), Some(6));
    drop(first);
    assert!(server.log_in("Mumble", "Third", "").is_ok());
}

#[test]
fn the_admin_password_allows_moving_muting_kicking_and_banning() {
    let server = Server::new(&[("mumble_allowExternalConnections", "true")]);
    server.voice.create_channel(5);
    let mut guest = server.log_in("Mumble", "Guest", "wrong").ok().unwrap();
    let mut admin = server.log_in("Mumble", "Admin", "secret").ok().unwrap();
    assert!(admin.lease.admin() && !guest.lease.admin());
    let change = |session| UserState {
        session: Some(session),
        channel_id: Some(1),
        deaf: Some(true),
        ..Default::default()
    };
    last::<UserState>(&mut admin, USER_STATE);
    guest.lease.update(change(admin.lease.session));
    assert_eq!(last::<UserState>(&mut admin, USER_STATE), None);
    admin.lease.update(change(guest.lease.session));
    let update = last::<UserState>(&mut guest, USER_STATE).unwrap();
    assert_eq!(update.actor, Some(admin.lease.session));
    assert_eq!((update.channel_id, update.mute), (Some(1), Some(true)));

    let kick = |session, ban| UserRemove {
        session,
        reason: Some("Rules".into()),
        ban: Some(ban),
        actor: None,
    };
    guest.lease.kick(kick(admin.lease.session, true));
    assert!(admin.lease.active());
    admin.lease.kick(kick(guest.lease.session, false));
    let notice = std::iter::from_fn(|| guest.outgoing.try_recv().ok())
        .find(|(packet, _)| packet.starts_with(&USER_REMOVE.to_be_bytes()))
        .map(|(packet, _)| UserRemove::decode(&packet[6..]).unwrap())
        .unwrap();
    assert_eq!(notice.reason.as_deref(), Some("Rules"));
    assert!(!guest.lease.active());

    let guest = server.log_in("Mumble", "Guest", "").ok().unwrap();
    admin.lease.kick(kick(guest.lease.session, true));
    assert_eq!(server.log_in("Mumble", "Guest", "").err(), Some(0));
    let query = BanList {
        query: Some(true),
        ..Default::default()
    };
    let list = admin.lease.bans(query).unwrap();
    let list = BanList::decode(&list[6..]).unwrap();
    assert_eq!(list.bans.len(), 1);
    assert_eq!(list.bans[0].name.as_deref(), Some("Guest"));
    assert!(admin.lease.bans(BanList::default()).is_none());
    assert!(server.log_in("Mumble", "Guest", "").is_ok());
}

#[test]
fn bans_cover_address_ranges() {
    let ban = |address: IpAddr, mask| Ban {
        address: mapped(address).to_vec(),
        mask,
        ..Default::default()
    };
    let address = IpAddr::from(ADDRESS);
    let network = IpAddr::from([203, 0, 113, 0]);
    assert!(covers(&ban(address, 128), address) && covers(&ban(address, 32), address));
    assert!(covers(&ban(network, 24), address) && covers(&ban(network, 120), address));
    assert!(!covers(&ban(network, 128), address));
    assert!(!covers(&ban([198, 51, 100, 7].into(), 24), address));
    assert!(!covers(&Ban::default(), address));
}

#[test]
fn connections_from_one_address_are_limited() {
    let server = Server::new(&[("mumble_maxClientsPerIP", "2")]);
    let open = || server.voice.open_connection(ADDRESS.into());
    let first = open();
    let second = open();
    assert!(first.is_some() && second.is_some() && open().is_none());
    assert!(
        server
            .voice
            .open_connection([198, 51, 100, 7].into())
            .is_some()
    );
    drop(first);
    assert!(open().is_some());
    drop(second);
    assert!(server.voice.state().connections.is_empty());
    StartupState::write(&server.settings).set_convar(b"mumble_maxClientsPerIP", b"0");
    assert!(open().is_some());
}
