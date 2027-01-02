mod arrays;
mod codec;
pub(super) mod control;
mod event_log;
mod events;
mod population;
mod replication;
pub(super) mod state_bags;
mod world;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};

use anyhow::Result;

use crate::config::{BlockList, OneSyncSettings, SharedStartupState, StartupState};

use self::{codec::Dictionary, control::ObjectIds, replication::Replication};
use super::sessions::Sessions;
use state_bags::ingress::{PacketDecision, PeerBudget, StateBagIngress, StateBagPacket};

pub(super) use events::{GameEvent, Hit, MESSAGE as GAME_EVENT_MESSAGE};
pub(super) use replication::ShotThroughWall;
pub(crate) use replication::pack_fog_of_war;
pub(crate) use world::{
    ClientStateBagWrite, DECOY_NEEDS_ONESYNC, DecoyAction, DecoyAnim, DecoyBehavior, DecoyChange,
    DecoyPose, DecoyResult, DecoyShot, DecoyWeapon, Entity as ScriptEntity, ObjectIdCounts,
    OrphanMode, PlayerModifiers, PlayerProtection, PlayerWanted, ScriptWorld, SpawnKind,
    WorldEvent, in_world,
};

pub(super) const ARRAY_UPDATE_MESSAGE: &str = "msgArrayUpdate";

#[cfg(test)]
pub(super) const HEADSHOT: [u8; 23] = [
    0xef, 0xf8, 0x95, 0xb5, 0x20, 0x00, 0x04, 0x02, 0x00, 0xe4, 0xb0, 0x00, 0xe0, 0x03, 0xa0, 0x1c,
    0xe5, 0x2b, 0xcc, 0x8b, 0x10, 0x05, 0xa4,
];

#[cfg(test)]
pub(super) use codec::encode_test_clone_bits;
pub(super) use world::RpcTarget;

const MANDATED_DEFAULT_GAME_BUILD: u16 = 3889;

fn event_layout_build(state: &StartupState) -> u16 {
    state
        .convar(b"sv_enforceGameBuild")
        .and_then(|value| std::str::from_utf8(value).ok()?.parse::<u16>().ok())
        .map_or(MANDATED_DEFAULT_GAME_BUILD, |build| {
            build.max(MANDATED_DEFAULT_GAME_BUILD)
        })
}

const REFUSED_PROJECTILE_LIFETIME: std::time::Duration = std::time::Duration::from_secs(30);

pub(super) struct OneSync {
    arrays: arrays::Arrays,
    dictionary: Dictionary,
    objects: Arc<Mutex<ObjectIds>>,
    replication: Replication,
    population: Option<population::Population>,
    player_capacity: u16,
    state_bag_ingress: StateBagIngress,
    state: SharedStartupState,
    extended_ids: bool,
    game_build: u16,
    redm: bool,
    last_scene_denial: Option<std::time::Instant>,
    refused_projectiles: std::collections::BTreeMap<u16, std::time::Instant>,
}

impl OneSync {
    pub(super) fn new(
        dictionary_path: &Path,
        settings: OneSyncSettings,
        player_capacity: u16,
        state: SharedStartupState,
    ) -> Result<Self> {
        let game_build = event_layout_build(&StartupState::read(&state));
        let mut replication = Replication::new(settings.extended_ids);
        replication.big = settings.big;
        let dictionary = Dictionary::load(dictionary_path)?;
        let root = StartupState::read(&state).server_root.clone();
        let redm = StartupState::read(&state).game_name() == "rdr3";
        let requested = !redm
            && [
                b"sv_enablefogofwar".as_slice(),
                b"sv_shotcheck",
                b"sv_mapnatives",
            ]
            .iter()
            .any(|name| StartupState::read(&state).convar(name) == Some(b"true"));
        if requested {
            crate::portable::fog::activate_updates(&root);
        }
        let initialized = replication.initialize_settings(&mut StartupState::write(&state));
        match initialized {
            Err(error) => crate::portable::fog::unavailable(root, error),
            Ok(()) if requested => crate::portable::fog::check_for_updates(root),
            Ok(()) => {}
        }
        replication.set_trace(
            std::env::var("FXSERVER_RUST_LOG_TRANSPORT").is_ok_and(|value| value == "1"),
        );
        Ok(Self {
            arrays: arrays::Arrays::new(redm),
            dictionary,
            objects: Arc::new(Mutex::new(ObjectIds::new(settings.extended_ids))),
            replication,
            population: settings.population.then(population::Population::default),
            player_capacity,
            state_bag_ingress: StateBagIngress::new(state.clone()),
            state,
            extended_ids: settings.extended_ids,
            game_build,
            redm,
            last_scene_denial: None,
            refused_projectiles: std::collections::BTreeMap::new(),
        })
    }

    #[cfg(test)]
    pub(super) fn test_state(&self) -> SharedStartupState {
        self.state.clone()
    }

    #[cfg(test)]
    pub(super) fn enable_fog_for_test(&mut self, root: &Path) -> Result<()> {
        let mut state = StartupState::write(&self.state);
        state.server_root = root.to_owned();
        state.set_convar(b"sv_enableFogOfWar", b"true");
        drop(state);
        self.load_map_for_test()
    }

    #[cfg(test)]
    pub(super) fn load_map_for_test(&mut self) -> Result<()> {
        self.replication
            .initialize_settings(&mut StartupState::write(&self.state))
    }

    #[cfg(test)]
    pub(super) fn enable_big_for_test(&mut self) {
        self.replication.big = true;
    }

    #[cfg(test)]
    pub(crate) fn for_test(player_capacity: u16) -> Self {
        Self::for_test_with_id_width(player_capacity, false)
    }

    #[cfg(test)]
    pub(in crate::server) fn for_test_with_id_width(
        player_capacity: u16,
        extended_ids: bool,
    ) -> Self {
        Self::for_test_with_state(
            player_capacity,
            extended_ids,
            StartupState::new(&crate::config::ServerConfig::default()),
        )
    }

    #[cfg(test)]
    pub(super) fn for_test_with_state(
        player_capacity: u16,
        extended_ids: bool,
        state: SharedStartupState,
    ) -> Self {
        let game_build = event_layout_build(&StartupState::read(&state));
        let redm = StartupState::read(&state).game_name() == "rdr3";
        let mut replication = Replication::new(extended_ids);
        replication.redm = redm;
        Self {
            arrays: arrays::Arrays::new(redm),
            dictionary: Dictionary::for_test(),
            objects: Arc::new(Mutex::new(ObjectIds::new(extended_ids))),
            replication,
            population: None,
            player_capacity,
            state_bag_ingress: StateBagIngress::new(state.clone()),
            state,
            extended_ids,
            game_build,
            redm,
            last_scene_denial: None,
            refused_projectiles: std::collections::BTreeMap::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn enable_population_for_test(&mut self) {
        self.population = Some(population::Population::default());
    }

    pub(super) fn create_script_world(&mut self) -> ScriptWorld {
        let world = ScriptWorld::with_object_ids(self.objects.clone(), self.state.clone());
        self.replication.set_script_world(world.clone());
        world
    }

    #[cfg(test)]
    pub(super) fn set_script_world(&mut self, world: ScriptWorld) {
        self.objects = world.object_ids();
        self.replication.set_script_world(world);
    }

    pub(super) fn fog_enabled(&self) -> bool {
        self.replication.settings.fog_of_war
    }

    pub(super) fn needs_latency(&self) -> bool {
        self.fog_enabled() || self.replication.settings.shot_check
    }

    pub(super) fn shot_through_wall(
        &mut self,
        shooter: u16,
        victim: u16,
        event: &GameEvent<'_>,
    ) -> Option<ShotThroughWall> {
        if !self.replication.settings.shot_check {
            return None;
        }
        let weapon = event.bullet_hit(self.replication.player_entity_id(victim)?)?;
        self.replication
            .shot_through_wall(shooter, victim, weapon, control::clock_millis())
    }

    pub(super) fn report_latency(&mut self, id: u16, millis: u64) {
        self.replication.report_latency(id, millis);
    }

    pub(super) fn report_camera(&mut self, id: u16, payload: &[u8]) {
        self.replication.report_camera(id, payload);
    }

    pub(super) fn start_random_test(&mut self, now: u64, sessions: &Sessions) {
        let Some(id) = self.replication.random_suspect(now) else {
            return;
        };
        if let Some(world) = self.replication.script_world()
            && let Some(name) = sessions.player_name(id.into())
            && world.start_random_decoy(id, &name, || sessions.reserve_decoy_id())
        {
            self.replication.count_random_test(id);
        }
    }

    pub(super) fn report_shot(&mut self, id: u16) {
        self.replication.report_shot(id);
    }

    pub(super) fn refresh_settings(&mut self) -> bool {
        let previous = self.arq();
        self.replication.refresh_settings(&self.state);
        previous != self.arq()
    }

    pub(super) fn watch_maps(&mut self) -> Option<std::sync::mpsc::Sender<Vec<PathBuf>>> {
        let root = StartupState::read(&self.state).server_root.clone();
        self.replication.watch_maps(root)
    }

    pub(super) fn process_world(&mut self, now: u64) -> BTreeSet<u16> {
        self.replication.receive_maps();
        let mut occupied = BTreeSet::new();
        let transfers = self
            .replication
            .process_tick(now, self.population.as_ref(), &mut occupied);
        if !transfers.is_empty() {
            let mut objects = self.objects.lock().expect("OneSync object ID lock");
            for (object, previous, owner) in transfers {
                objects.transfer(object, previous, owner);
            }
        }
        self.replication.learn(now, || {
            let root = StartupState::read(&self.state).server_root.clone();
            (root, self.game_build)
        });
        self.replication.run_decoys(now, &self.objects);
        occupied
    }

    pub(super) fn takes_decoy_hit(&self, sender: u16, event: &GameEvent<'_>) -> bool {
        let Some(decoy) = self.replication.decoy_of(sender) else {
            return false;
        };
        if event.name != "WEAPON_DAMAGE_EVENT" || !event.targets(decoy) {
            return false;
        }
        if let Some(world) = self.replication.script_world() {
            world.update_decoy(sender, |report| {
                report.shots = report.shots.saturating_add(1);
            });
            if let Some(distance) = self.replication.decoy_distance(sender) {
                world.tell_decoy_shot(sender, distance, true);
            }
        }
        event.target_ids().len() == 1
    }

    pub(super) fn keep_dropped_player(&self, player: u16) {
        if let Some(world) = self.replication.script_world() {
            world.keep_dropped_player(player);
        }
    }

    pub(super) fn strict_players(&self) -> BTreeSet<u16> {
        self.replication
            .script_world()
            .map(ScriptWorld::strict_players)
            .unwrap_or_default()
    }

    pub(super) fn snapshot_player_ped(&self, player: u16) -> Option<Arc<ScriptEntity>> {
        self.replication.snapshot_player_ped(player)
    }

    pub(super) fn player_ped(&self, player: u16) -> Option<i32> {
        self.replication.player_ped(player)
    }

    pub(super) fn rpc_target(&self, handle: i32) -> Option<RpcTarget> {
        self.replication.rpc_target(handle)
    }

    pub(super) fn big(&self) -> bool {
        self.replication.big
    }

    pub(super) fn set_player_name(&mut self, player: u16, name: &str) {
        if self.big() {
            self.replication.names.insert(player, Arc::from(name));
        }
    }

    pub(super) fn take_slot_events(&mut self, player: u16) -> Vec<replication::SlotEvent> {
        self.replication.take_slot_events(player)
    }

    #[cfg(test)]
    pub(super) fn add_peer(&mut self, player: u16) {
        self.replication.add_peer(player);
    }

    pub(super) fn add_peer_at(&mut self, player: u16, slot: u16) {
        self.replication.add_peer_at(player, slot);
    }

    pub(super) fn remove_peer(&mut self, player: u16) {
        self.refused_projectiles.remove(&player);
        if let Some(slot) = self.replication.player_slot(player) {
            self.arrays.remove_player(player, slot);
        }
        let transfers = self.replication.remove_peer(player);
        self.replication.names.remove(&player);
        let mut objects = self.objects.lock().expect("OneSync object ID lock");
        for (entity, owner) in transfers {
            objects.transfer(entity, player, owner);
        }
        objects.remove_player(player);
        drop(objects);
        if let Some(population) = &mut self.population {
            population.remove(player);
        }
    }

    pub(super) fn receive_array_update(&mut self, player: u16, body: &[u8]) {
        if let Some(bucket) = self.replication.player_bucket(player)
            && let Some(slot) = self.replication.player_slot(player)
        {
            self.arrays.read_limit(&self.state);
            self.arrays
                .receive(player, slot, bucket, control::clock_millis(), body);
        }
    }

    pub(super) fn prune_arrays(&mut self) {
        if self.arrays.has_elements() {
            let active_buckets = self.replication.active_buckets();
            self.arrays.prune(|bucket| active_buckets.contains(&bucket));
        }
    }

    pub(super) fn send_array_updates(&mut self, player: u16, send: impl FnMut(&[u8]) -> bool) {
        if self.arrays.has_elements()
            && let Some(bucket) = self.replication.player_bucket(player)
            && let Some(slot) = self.replication.player_slot(player)
        {
            self.arrays.send(slot, bucket, send);
        }
    }

    pub(super) fn population_updates(&mut self, now: u64) -> Vec<(u16, Vec<u8>)> {
        self.population
            .as_mut()
            .map_or_else(Vec::new, |population| {
                population.update(now, self.replication.population_positions())
            })
    }

    pub(super) fn resend_population_snapshot(&mut self, player: u16) {
        if let Some(population) = &mut self.population {
            population.resend_snapshot(player);
        }
    }

    pub(super) fn grant(&mut self, player: u16, count: usize) -> Vec<u8> {
        let mut objects = self.objects.lock().expect("OneSync object ID lock");
        let count = count.min(objects.remaining_share(player, self.player_capacity));
        objects.grant(player, count, |id| self.replication.id_is_pending(id))
    }

    pub(super) fn route(&mut self, player: u16, payload: &[u8]) -> Option<Vec<u8>> {
        let packet = codec::decode_client(payload, self.extended_ids, self.redm, &self.dictionary)?;
        let batch = self.replication.handle(player, packet, |id| {
            self.objects
                .lock()
                .expect("OneSync object ID lock")
                .owns(player, id)
        })?;
        let mut objects = self.objects.lock().expect("OneSync object ID lock");
        for (object, owner) in batch.transfers {
            objects.transfer(object, player, owner);
        }
        codec::encode_acks(batch.frame, &batch.acks, self.extended_ids)
    }

    pub(super) fn read_game_event<'a>(&self, sender: u16, body: &'a [u8]) -> Option<GameEvent<'a>> {
        let mut event = if self.redm {
            GameEvent::read_redm(body)?
        } else {
            GameEvent::read(body, codec::id_width(self.extended_ids), self.game_build)?
        };
        let unseen = event.reaches_unseen();
        event.resolve_targets(|id| {
            if !self.game_event_reaches(sender, id, unseen) {
                return None;
            }
            self.replication.player_entity_id(id)
        });
        Some(event)
    }

    pub(super) fn allows_scene_event(&mut self, sender: u16, event: &GameEvent<'_>) -> bool {
        let Some(participants) = event.scene_participants() else {
            return true;
        };
        if self.replication.allows_scene_entities(sender, participants) {
            return true;
        }
        let now = std::time::Instant::now();
        if self
            .last_scene_denial
            .is_none_or(|last| now.duration_since(last) > std::time::Duration::from_secs(120))
        {
            self.last_scene_denial = Some(now);
            eprintln!(
                "A client (netID {sender}) tried to use NetworkStartSynchronisedScene, but it was rejected.\n\
                 Synchronized Scenes that include remotely owned entities need to be allowlisted. \
                 To fix this, use \"SetEntityRemoteSyncedScenesAllowed(entityId, true)\"."
            );
        }
        false
    }

    pub(super) fn blocks_weapon(
        &mut self,
        sender: u16,
        event: &GameEvent<'_>,
        config: Option<&StartupState>,
    ) -> bool {
        let blocked =
            |weapon| config.is_some_and(|config| config.blocks(BlockList::Weapons, weapon));
        if event.weapons().into_iter().any(blocked) {
            if event.is_projectile() {
                self.refused_projectiles
                    .insert(sender, std::time::Instant::now());
            }
            return true;
        }
        event.is_explosion()
            && (self
                .refused_projectiles
                .get(&sender)
                .is_some_and(|refused| refused.elapsed() < REFUSED_PROJECTILE_LIFETIME)
                || self
                    .replication
                    .script_world()
                    .and_then(|world| world.player_weapon(sender))
                    .is_some_and(blocked))
    }

    pub(super) fn can_route_game_event(
        &self,
        sender: u16,
        target: u16,
        event: &GameEvent<'_>,
        config: Option<&crate::config::StartupState>,
    ) -> bool {
        event.targets(target)
            && self.game_event_reaches(sender, target, event.reaches_unseen())
            && event.vehicle.is_none_or(|id| {
                let setting = |name| {
                    config.and_then(|config| {
                        std::str::from_utf8(config.convar(name)?).ok()?.parse().ok()
                    })
                };
                let filter = world::RequestControlFilter::from_convar(
                    setting(b"sv_filterRequestControl").unwrap_or(0),
                );
                self.replication.can_forward_control_request(
                    sender,
                    target,
                    id,
                    filter,
                    setting(b"sv_filterRequestControlSettleTimer").unwrap_or(30000),
                    config
                        .map(StartupState::entity_lockdown)
                        .unwrap_or_default(),
                )
            })
    }

    pub(super) fn unseen_hit(
        &self,
        sender: u16,
        target: u16,
        event: &GameEvent<'_>,
    ) -> Option<Hit> {
        if self.game_event_in_scope(sender, target) {
            return None;
        }
        event.hit(self.replication.player_entity_id(target)?, |id| {
            self.replication.owns(target, id)
        })
    }

    pub(super) fn unseen_takeover(
        &self,
        sender: u16,
        owner: u16,
        event: &GameEvent<'_>,
    ) -> Option<u16> {
        event.wanted_vehicle().filter(|&id| {
            !self.game_event_in_scope(sender, owner)
                && self.replication.can_take_over(sender, owner, id)
        })
    }

    pub(super) fn take_over(&mut self, sender: u16, owner: u16, id: u16) {
        if !self.replication.can_take_over(sender, owner, id) {
            return;
        }
        let mut objects = self.objects.lock().expect("OneSync object ID lock");
        for (object, target) in self.replication.transfer_entity(owner, sender, id) {
            objects.transfer(object, owner, target);
        }
    }

    fn game_event_reaches(&self, sender: u16, target: u16, unseen: bool) -> bool {
        self.game_event_in_scope(sender, target)
            || (unseen
                && sender != target
                && self.replication.peers_share_bucket(sender, target)
                && self.replication.unseen_player_in_range(sender, target))
    }

    pub(super) fn game_event_in_scope(&self, sender: u16, target: u16) -> bool {
        sender != target
            && self.replication.peers_share_bucket(sender, target)
            && self.replication.player_relevant_to(sender, target)
    }

    pub(super) fn reap_state_bags<'a>(
        &self,
        recipients: impl Iterator<Item = &'a state_bags::SentBags>,
    ) {
        self.replication.reap_state_bags(recipients);
    }

    pub(super) fn receive_state_bag(
        &self,
        player: u16,
        slot: u16,
        budget: &mut PeerBudget,
        legacy: bool,
        body: &[u8],
    ) -> PacketDecision {
        let decision = self
            .state_bag_ingress
            .check(budget, legacy, body.len(), Instant::now());
        if decision == PacketDecision::Accept
            && !legacy
            && let Some(packet) = StateBagPacket::parse_v2(body)
        {
            self.replication.queue_state_bag_write(player, slot, packet);
        }
        decision
    }

    #[cfg(test)]
    pub(super) fn state_bag_updates(
        &self,
        player: u16,
        sent: &mut state_bags::SentBags,
    ) -> Vec<state_bags::BagUpdate> {
        self.replication.state_bag_updates(player, sent)
    }

    pub(super) fn bag_holders(&self) -> replication::BagHolders {
        self.replication.bag_holders()
    }

    pub(super) fn state_bag_updates_from(
        &self,
        holders: &replication::BagHolders,
        player: u16,
        sent: &mut state_bags::SentBags,
    ) -> Vec<state_bags::BagUpdate> {
        self.replication
            .state_bag_updates_from(holders, player, sent)
    }

    pub(super) fn arq(&self) -> bool {
        self.replication.settings.arq
    }

    pub(super) fn ack(&mut self, player: u16, packet: &[u8]) {
        self.replication.handle_ack(player, packet);
    }

    pub(super) fn nack(&mut self, player: u16, packet: &[u8]) {
        self.replication.handle_nak(player, packet);
    }

    #[cfg(test)]
    pub(super) fn frame(&mut self, player: u16, now_millis: u64) -> Option<Vec<Vec<u8>>> {
        self.replication
            .frame_with_population(player, now_millis, self.population.as_ref())
    }

    pub(super) fn spatial_index(&self) -> Option<replication::SpatialIndex> {
        self.replication.spatial_index()
    }

    pub(super) fn frames_for_tick(
        &mut self,
        players: &[u16],
        now_millis: u64,
        occupied: &BTreeSet<u16>,
        index: Option<&replication::SpatialIndex>,
        deadline: std::time::Instant,
    ) -> Vec<Option<Vec<Vec<u8>>>> {
        let deadline = self.big().then_some(deadline);
        self.replication.frames_for_tick(
            players,
            now_millis,
            self.population.as_ref(),
            occupied,
            index,
            self.replication.settings.threads,
            deadline,
        )
    }
}
