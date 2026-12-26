use std::{
    collections::{BTreeSet, HashMap},
    error, fmt,
    sync::Arc,
};

use ferrum_asset::Assets;
use ferrum_core::{Quat, Transform, Vec3, Writer};
use ferrum_object::{Arena, Class, Handle, Object, PropertyError, StaticClass, Value};
use ferrum_physics::{BodyDesc, BodyId, BodyKind, PhysicsScene};
use ferrum_ui::{Part, Ui};

use crate::{
    components::WaterZone,
    Actor, ActorId, ClassRegistry, Component, ComponentId, Ctx, GameMode, Music, PlayerController, PlayerInput, Solids,
    TickGroup,
    actor::{ActorRecord, Share},
    actors::ParticleActor,
    component::ComponentRecord,
    components::Terrain,
    errands::Errands,
    kinds::Kinds,
    level::{Inset, Placed},
    news::{Bookmark, News},
    players::{Audience, Company, Cue},
    sounds::Sounds,
    streaming::{Sleep, Stream},
    timer::Timers,
};

/// Longest step the simulation takes. Slower frames run in slow motion instead
/// of letting things tunnel through each other.
const MAX_DELTA: f32 = 1.0 / 15.0;

/// Everything in a running level.
pub struct World {
    pub physics: PhysicsScene,
    pub input: PlayerInput,
    pub player: PlayerController,
    pub game_mode: GameMode,
    pub music: Music,
    /// Menus and everything else that lies over the image.
    pub ui: Ui,
    pub(crate) sounds: Sounds,
    /// Characters that are on their way somewhere.
    pub(crate) errands: Errands,
    pub(crate) solids: Arc<Solids>,
    pub(crate) stream: Stream,
    /// The other players, if there are any.
    pub(crate) company: Company,
    /// Actors that come with the level, in the order of the level.
    pub(crate) placed: Vec<ActorId>,
    pub(crate) insets: Vec<Inset>,
    pub(crate) level_files: BTreeSet<String>,
    pub(crate) level_name: String,
    pub(crate) classes: ClassRegistry,
    pub(crate) actors: Arena<ActorRecord>,
    /// Where each actor has been, for a few seconds, so a shot can be aimed
    /// at where the target was when the trigger was pulled.
    history: HashMap<ActorId, Vec<(f64, Vec3)>>,
    pub(crate) components: Arena<ComponentRecord>,
    news: News,
    /// Actors that do something on their own, those that are about to leave, and
    /// parts whose bodies may move. Levels can have so many others that looking
    /// at all of them in every frame would take too long.
    busy: BTreeSet<ActorId>,
    pub(crate) leaving: BTreeSet<ActorId>,
    movers: BTreeSet<ComponentId>,
    /// Whoever moved since then may have fallen out of the world.
    falls: Bookmark,
    actor_kinds: Kinds<ActorRecord>,
    pub(crate) component_kinds: Kinds<ComponentRecord>,
    pub(crate) timers: Timers,
    /// Moments in clips that went by, for the actors that play them.
    pub(crate) moments: Vec<(ActorId, String)>,
    /// Finds actors by name.
    pub(crate) names: HashMap<String, ActorId>,
    /// The last number given out per kind of generated name.
    pub(crate) numbers: HashMap<String, u32>,
    pub(crate) time: f64,
    pub(crate) frame: u64,
    /// Where the row of random numbers has got to.
    pub(crate) chance: u64,
    /// How many actors there have ever been.
    births: u64,
    /// Actors of the level that are gone: their number, class and name.
    pub(crate) gone: Vec<(u32, &'static Class, String)>,
    playing: bool,
    /// Only finds out what actors are made of: loads nothing, builds no bodies.
    pub(crate) is_probe: bool,
}

/// What an actor and its parts do when it is their turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Work {
    All,
    /// Only what changes the game.
    Deeds,
    /// Only what changes how things look.
    Shows,
}

impl World {
    /// An empty world with nothing but the built-in shapes to fill it.
    pub fn new(classes: ClassRegistry) -> Self {
        Self::with_assets(classes, Arc::default())
    }

    pub fn with_assets(classes: ClassRegistry, assets: Arc<Assets>) -> Self {
        Self {
            physics: PhysicsScene::default(),
            input: PlayerInput::default(),
            player: PlayerController::default(),
            game_mode: GameMode::default(),
            music: Music::default(),
            ui: Ui::default(),
            sounds: Sounds::default(),
            errands: Errands::default(),
            solids: Arc::new(Solids::new(assets)),
            stream: Stream::default(),
            company: Company::default(),
            history: HashMap::new(),
            placed: Vec::new(),
            insets: Vec::new(),
            level_files: BTreeSet::new(),
            level_name: String::new(),
            classes,
            actors: Arena::default(),
            components: Arena::default(),
            news: News::default(),
            busy: BTreeSet::new(),
            leaving: BTreeSet::new(),
            movers: BTreeSet::new(),
            falls: Bookmark::default(),
            actor_kinds: Kinds::default(),
            component_kinds: Kinds::default(),
            timers: Timers::default(),
            moments: Vec::new(),
            names: HashMap::new(),
            numbers: HashMap::new(),
            time: 0.0,
            frame: 0,
            chance: 0,
            births: 0,
            gone: Vec::new(),
            playing: false,
            is_probe: false,
        }
    }

    /// What the level is called.
    pub fn level_name(&self) -> &str {
        &self.level_name
    }

    /// Everything that actors can be.
    pub fn classes(&self) -> &ClassRegistry {
        &self.classes
    }

    /// Models, materials and everything else that comes from files.
    pub fn assets(&self) -> &Arc<Assets> {
        &self.solids.assets
    }

    // ---- Simulation ----

    /// Starts the game: the player gets a pawn, and every actor begins play.
    pub fn begin_play(&mut self) {
        if self.playing {
            return;
        }
        // Whoever looks for the player when they begin has to find somebody.
        if !self.is_guest() && !self.company.is_empty_seat {
            self.spawn_player();
        }
        self.playing = true;
        for actor in self.actor_ids() {
            if !self.is_asleep(actor) {
                self.start_actor(actor);
            }
        }
        for widget in &self.game_mode.hud {
            self.ui.show_here(widget);
        }
    }

    /// Advances the game by one frame.
    pub fn tick(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, MAX_DELTA);
        self.time += f64::from(dt);
        self.input.update();
        if let Some(pawn) = self.player.pawn {
            self.with_actor(pawn, |actor, ctx| actor.player_input(ctx, dt));
        }
        self.go_on(dt);
    }

    /// Everything that happens in a frame after the players had their say.
    pub(crate) fn go_on(&mut self, dt: f32) {
        self.frame += 1;
        self.begin_errands();
        self.run_timers(dt);
        self.tick_group(TickGroup::PrePhysics, dt);
        self.step_physics(dt);
        self.tick_group(TickGroup::PostPhysics, dt);
        self.handle_falls();
        self.remove_doomed();
        self.update_streaming();
        self.prepare_errands();
        self.update_sounds(dt);
        // Everybody has had the chance to see which buttons were pressed.
        self.ui.forget_calls();
        self.record_history();
    }

    /// Keeps a few seconds of where every actor was.
    fn record_history(&mut self) {
        let ids: Vec<ActorId> = self.actors.iter().map(|(id, _)| id).collect();
        let now = self.time;
        for id in ids {
            let place = self.actor_transform(id).translation;
            let row = self.history.entry(id).or_default();
            row.push((now, place));
            if row.len() > 400 {
                row.drain(0..80);
            }
        }
    }

    /// Where an actor was at `when`, between the frames that were kept.
    pub fn position_at(&self, id: ActorId, when: f64) -> Option<Vec3> {
        let row = self.history.get(&id)?;
        let (first, last) = row.first().zip(row.last())?;
        if when <= first.0 {
            return Some(first.1);
        }
        if when >= last.0 {
            return Some(last.1);
        }
        let i = row.partition_point(|(t, _)| *t < when);
        let (t0, p0) = row[i - 1];
        let (t1, p1) = row[i];
        let k = ((when - t0) / (t1 - t0)) as f32;
        Some(p0 + (p1 - p0) * k)
    }

    /// For a level that is only looked at: fire burns and water flows, but
    /// nothing happens.
    pub fn show(&mut self, dt: f32) {
        self.time += f64::from(dt);
        let parts = self.components.iter().filter(|(_, part)| part.object.as_ref().is_some_and(|part| part.is_show()));
        for id in parts.map(|(id, _)| id).collect::<Vec<_>>() {
            self.with_component(id, Audience::Nobody, |part, ctx| part.tick(ctx, id, dt));
        }
        self.moments.clear();
    }

    /// What the pawn of a player does in a frame before physics has its turn.
    /// When several play together, the computer of the player and the host do
    /// this both, one command after another.
    pub(crate) fn play(&mut self, pawn: ActorId, dt: f32) {
        let audience = self.audience_of(pawn);
        self.with_actor_for(pawn, audience, |actor, ctx| actor.player_input(ctx, dt));
        self.tick_actor(pawn, TickGroup::PrePhysics, dt, Work::Deeds);
    }

    /// Game time in seconds.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// Guests see the time of the host.
    pub(crate) fn set_time(&mut self, time: f64) {
        self.time = time;
    }

    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// A number from 0 up to 1. Every game gets the same ones in the same
    /// order, so that it can be repeated.
    pub fn random(&mut self) -> f32 {
        // SplitMix64 by Sebastiano Vigna.
        self.chance = self.chance.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.chance;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((x ^ (x >> 31)) >> 40) as f32 / (1_u32 << 24) as f32
    }

    /// Whether the game has begun, as opposed to a level that is only looked at.
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    fn tick_group(&mut self, group: TickGroup, dt: f32) {
        let is_here = |id: &ActorId| self.actors.get(*id).is_some_and(|record| !record.doomed);
        let busy: Vec<_> = self.busy.iter().copied().filter(is_here).collect();
        for actor in busy {
            if !self.is_asleep(actor) {
                self.tick_actor(actor, group, dt, self.work_of(actor, group));
            }
        }
    }

    /// What is left to do for an actor in this frame.
    fn work_of(&self, actor: ActorId, group: TickGroup) -> Work {
        let others = || self.company.others.iter().any(|(player, _)| player.pawn == Some(actor));
        let is_done = match self.company.part {
            Part::Alone => false,
            // Pawns of the others have done what they were told, see `play`.
            Part::Host => group == TickGroup::PrePhysics && others(),
            Part::Guest => {
                group == TickGroup::PrePhysics && self.player.pawn == Some(actor)
                    || self.actors.get(actor).is_some_and(|record| record.share.is_foreign)
            }
        };
        if is_done { Work::Shows } else { Work::All }
    }

    /// Who has to be told about the sounds that an actor makes by itself.
    pub(crate) fn audience_of(&self, actor: ActorId) -> Audience {
        if !self.is_host() {
            return Audience::Nobody;
        }
        let behavior = self.actors.get(actor).and_then(|record| record.behavior.as_ref());
        if behavior.is_some_and(|actor| actor.runs_at_guests()) {
            return Audience::Nobody;
        }
        let others = self.company.others.iter().map(|(player, _)| player);
        others.into_iter().find(|player| player.pawn == Some(actor)).map_or(Audience::All, |p| Audience::Except(p.id))
    }

    fn tick_actor(&mut self, actor: ActorId, group: TickGroup, dt: f32, work: Work) {
        let audience = self.audience_of(actor);
        // An actor ticks before its components, so movement components see the
        // input their actor gave them this very frame.
        if work != Work::Shows {
            self.with_actor_for(actor, audience, |object, ctx| {
                if object.tick_group() == group {
                    object.tick(ctx, dt);
                }
            });
        }
        let components = self.actors.get(actor).map(|r| r.components.clone()).unwrap_or_default();
        for component in components {
            self.with_component(component, audience, |object, ctx| {
                let is_show = object.is_show();
                let is_wanted = work == Work::All || is_show == (work == Work::Shows);
                if object.tick_group() == Some(group) && is_wanted {
                    let showing = is_show.then_some(actor);
                    let before = std::mem::replace(&mut ctx.world.company.showing, showing);
                    ctx.world.touch(component);
                    object.tick(ctx, component, dt);
                    ctx.world.company.showing = before;
                }
            });
        }
        for (actor, has_arrived) in self.take_errand_news() {
            self.with_actor_for(actor, audience, |actor, ctx| match has_arrived {
                true => actor.arrived(ctx),
                false => actor.gave_up(ctx),
            });
        }
        // Clips play on every computer, and so do the moments in them.
        for (actor, moment) in std::mem::take(&mut self.moments) {
            let before = self.company.showing.replace(actor);
            self.with_actor_for(actor, Audience::Nobody, |actor, ctx| actor.animation_event(ctx, &moment));
            self.company.showing = before;
        }
    }

    fn step_physics(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        self.update_joints();
        let body = |id: &ComponentId| self.components.get(*id)?.body.map(|(body, kind)| (*id, body, kind));
        let bodies: Vec<_> = self.movers.iter().filter_map(body).collect();
        for &(component, body, kind) in &bodies {
            if kind.is_moved_by_code() || kind == BodyKind::Trigger {
                let Transform { translation, rotation, .. } = self.component_transform(component);
                match kind {
                    BodyKind::Trigger => self.physics.follow(body, translation, rotation),
                    _ => self.physics.move_kinematic(body, translation, rotation),
                }
            }
        }
        let zones: Vec<(Vec3, Vec3, f32, f32, f32)> = self
            .components_of_type::<WaterZone>()
            .map(|(_, owner, zone)| {
                let here = self.actor_transform(owner).translation;
                (here, zone.half, zone.level, zone.lift, zone.drag)
            })
            .collect();
        for &(component, body, kind) in &bodies {
            if !matches!(kind, BodyKind::Dynamic { .. }) || !self.physics.is_awake(body) {
                continue;
            }
            let place = match self.physics.pose(body) {
                Some((place, _)) => place,
                None => continue,
            };
            for (here, half, level, lift, drag) in &zones {
                if (place.x - here.x).abs() > half.x || (place.y - here.y).abs() > half.y {
                    continue;
                }
                // Water keeps what is in it awake, or a crate sleeps at the top
                // of its bounce and hangs in the air.
                self.physics.set_body_sleeping(body, false);
                let depth = *level - place.z;
                if depth <= 0.0 {
                    continue;
                }
                let vel = self.physics.velocity(body);
                let damp = (1.0 - (*drag * dt).min(1.0)).max(0.0);
                self.physics.set_velocity(body, vel * damp + Vec3::Z * (*lift * depth.min(1.5) * dt));
            }
        }
        let overlaps = self.physics.step(dt);
        for &(component, body, kind) in &bodies {
            if matches!(kind, BodyKind::Dynamic { .. }) && self.physics.is_awake(body) {
                let (translation, rotation) = self.physics.pose(body).expect("body exists");
                let scale = self.component_transform(component).scale;
                self.place_component(component, Transform { translation, rotation, scale });
            }
        }
        if self.is_guest() {
            return;
        }
        self.break_joints();
        for overlap in overlaps {
            let (a, b) = (ActorId::from_bits(overlap.trigger), ActorId::from_bits(overlap.other));
            for (this, other) in [(a, b), (b, a)] {
                self.with_actor(this, |actor, ctx| match overlap.began {
                    true => actor.begin_overlap(ctx, other),
                    false => actor.end_overlap(ctx, other),
                });
            }
        }
    }

    /// Actors below the kill plane are removed; the player's pawn starts over.
    fn handle_falls(&mut self) {
        let kill_z = self.game_mode.kill_z;
        let actors: BTreeSet<_> = match self.news.read(&mut self.falls) {
            Some(parts) => parts.filter_map(|part| self.component_owner(part)).collect(),
            None => self.actor_ids().into_iter().collect(),
        };
        for actor in actors {
            if !self.is_alive(actor) || self.actor_transform(actor).translation.z >= kill_z {
                continue;
            }
            if self.is_player(actor) {
                // The host knows better.
                if !self.is_guest() {
                    self.as_player(actor, |world| {
                        let (start, view) = world.player_start(world.player.id);
                        world.teleport(actor, start);
                        world.player.control_rotation = view;
                    });
                }
            } else {
                self.destroy(actor);
            }
        }
    }

    /// Gives a pawn to the player whose turn it is.
    pub(crate) fn spawn_player(&mut self) {
        let class = self.game_mode.default_pawn.clone();
        if class.is_empty() || self.player.pawn.is_some() {
            return;
        }
        let (start, view) = self.player_start(self.player.id);
        let name = if self.player.id == 0 { "Player".to_owned() } else { format!("Player{}", self.player.id + 1) };
        match self.spawn_class(&class, &name, start, &[]) {
            Ok(pawn) => {
                if let Some(record) = self.actors.get_mut(pawn) {
                    record.transient = true;
                }
                self.possess(pawn);
                self.player.control_rotation = view;
            }
            Err(error) => ferrum_core::warn!("cannot spawn the default pawn: {error}"),
        }
    }

    pub fn possess(&mut self, pawn: ActorId) {
        if self.is_guest() && !self.company.is_applying {
            return;
        }
        self.wake_up(pawn);
        self.player.control_rotation = self.actor_transform(pawn).rotator();
        self.player.pawn = Some(pawn);
    }

    // ---- Actors ----

    /// Adds an actor built in code. If the game is running it begins play at
    /// once. Files that are missing are reported, and nobody is added.
    pub fn spawn<T: Actor + StaticClass>(&mut self, actor: T, transform: Transform) -> ActorId {
        let share = self.share_of_new(&actor);
        self.spawn_as(actor, transform, share)
    }

    fn spawn_as<T: Actor + StaticClass>(&mut self, actor: T, transform: Transform, share: Share) -> ActorId {
        let name = self.unique_name(actor.class().name);
        match self.construct(name, Box::new(actor), transform, &[], share) {
            Ok(id) => {
                self.actors.get_mut(id).expect("just added").transient = true;
                id
            }
            Err(error) => {
                ferrum_core::warn!("cannot spawn {}: {error}", T::static_class().name);
                ActorId::default()
            }
        }
    }

    /// Height of the landscape at a place, and which way it faces there.
    pub fn ground_at(&self, x: f32, y: f32) -> Option<(f32, Vec3)> {
        let grounds = self.components_of_type::<Terrain>().filter_map(|(id, _, terrain)| {
            let land = self.assets().terrain(terrain.terrain.as_str()).ok()?;
            let transform = self.component_transform(id);
            let place = transform.inverse_transform_point(Vec3::new(x, y, transform.translation.z));
            let (height, normal) = land.ground.surface(place.x, place.y)?;
            let top = transform.transform_point(place.with_z(height));
            Some((top.z, (transform.rotation * (normal / transform.scale)).normalize()))
        });
        grounds.max_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Sets off an effect that disappears once it is over.
    pub fn spawn_effect(&mut self, effect: &str, transform: Transform) -> ActorId {
        if self.is_replaying() {
            return ActorId::default();
        }
        self.tell(|| Cue::Effect { name: effect.to_owned(), place: transform });
        {
            let id =
                self.spawn_as(ParticleActor::once(effect), transform, Share { is_local: true, ..Share::default() });
            if let Some(record) = self.actors.get_mut(id) {
                record.effect = Some(effect.into());
            }
            id
        }
    }

    /// Whose business a new actor is.
    fn share_of_new(&self, actor: &dyn Actor) -> Share {
        let (is_guest, is_applying) = (self.is_guest(), self.company.is_applying);
        Share {
            is_foreign: is_guest && is_applying && !actor.runs_at_guests(),
            is_fleeting: is_guest && !is_applying,
            ..Share::default()
        }
    }

    /// Adds an actor by class name. Properties are named `property` on the
    /// actor itself or `Component.property` on one of its components.
    pub fn spawn_class(
        &mut self,
        class: &str,
        name: &str,
        transform: Transform,
        properties: &[(String, Value)],
    ) -> Result<ActorId, SpawnError> {
        let mut actor = self.classes.create(self.assets(), class)?;
        let (component_properties, own): (Vec<_>, Vec<_>) =
            properties.iter().cloned().partition(|(name, _)| name.contains('.'));
        for (property, value) in &own {
            actor.set_property(property, value).map_err(SpawnError::Property)?;
        }
        let name = if name.is_empty() { self.unique_name(class) } else { name.to_owned() };
        let share = self.share_of_new(&*actor);
        self.construct(name, actor, transform, &component_properties, share)
    }

    pub(crate) fn construct(
        &mut self,
        name: String,
        actor: Box<dyn Actor>,
        transform: Transform,
        component_properties: &[(String, Value)],
        share: Share,
    ) -> Result<ActorId, SpawnError> {
        let is_fleeting = share.is_fleeting;
        let id = self.insert_actor(name, actor, component_properties, share);
        if let Err(error) = self.build(id, transform) {
            self.remove_actor(id);
            return Err(error);
        }
        if self.playing && !self.is_probe && !is_fleeting {
            self.start_actor(id);
        }
        Ok(id)
    }

    fn insert_actor(
        &mut self,
        name: String,
        actor: Box<dyn Actor>,
        given: &[(String, Value)],
        share: Share,
    ) -> ActorId {
        let share = Share { born: mark_of(&*actor), ..share };
        let (ticks, is_fleeting) = (actor.ticks(), share.is_fleeting);
        self.births += 1;
        let id = self.actors.insert(ActorRecord {
            name: name.clone(),
            class: actor.class(),
            behavior: Some(actor),
            root: ComponentId::default(),
            components: Vec::new(),
            playing: false,
            doomed: false,
            transient: false,
            effect: None,
            on_ground: false,
            given: given.to_vec(),
            is_built: false,
            reach: None,
            sleep: None,
            needs: Arc::default(),
            inset: None,
            nth: self.births,
            share,
        });
        if let Some(actor) = self.actors.get(id).and_then(|record| record.behavior.as_ref()) {
            self.actor_kinds.add(actor.as_any(), id);
        }
        self.busy.extend(ticks.then_some(id));
        self.leaving.extend(is_fleeting.then_some(id));
        // If a name is used twice, it keeps pointing to whoever had it first.
        self.names.entry(name).or_insert(id);
        id
    }

    /// Adds an actor that sleeps until the player comes closer.
    pub(crate) fn add_asleep(&mut self, mut actor: Box<dyn Actor>, placed: &Placed) -> Result<ActorId, SpawnError> {
        let (parts, own): (Vec<_>, Vec<_>) =
            placed.properties.iter().cloned().partition(|(name, _)| name.contains('.'));
        for (property, value) in &own {
            actor.set_property(property, value).map_err(SpawnError::Property)?;
        }
        let name = if placed.name.is_empty() { self.unique_name(&placed.class) } else { placed.name.clone() };
        let share = self.share_of_new(&*actor);
        let id = self.insert_actor(name, actor, &parts, share);
        self.actors.get_mut(id).expect("just added").sleep = Some(Sleep::at(placed.transform));
        Ok(id)
    }

    /// Gives an actor its components.
    fn build(&mut self, id: ActorId, transform: Transform) -> Result<(), SpawnError> {
        self.build_parts(id, transform)?;
        self.finish_build(id)
    }

    pub(crate) fn build_parts(&mut self, id: ActorId, transform: Transform) -> Result<(), SpawnError> {
        let Some(record) = self.actors.get(id) else { return Ok(()) };
        // Whatever it leaves to chance comes out the same on every computer,
        // and also when it is built again after it was asleep.
        let chance = std::mem::replace(&mut self.chance, fnv(record.name.as_bytes()));
        let is_untouched = record.behavior.as_deref().is_some_and(|actor| mark_of(actor) == record.share.born);
        self.with_actor(id, |actor, ctx| actor.construct(ctx));
        self.chance = chance;
        if self.actors.get(id).is_some_and(|r| r.components.is_empty()) {
            let root = Box::new(crate::components::SceneComponent);
            self.add_component(id, "Root", root, ComponentId::default(), Transform::IDENTITY);
        }
        let record = self.actors.get_mut(id).expect("just added");
        if let Some(actor) = record.behavior.as_deref().filter(|_| is_untouched) {
            record.share.born = mark_of(actor);
        }
        record.share.parts = record.components.len();
        let problem = record.behavior.as_mut().and_then(|actor| actor.problem());
        let (root, given, is_placed) = (record.root, record.given.clone(), record.share.is_placed);
        self.components.get_mut(root).expect("root exists").relative = transform;
        self.forget_touches(id);
        problem.map_or(Ok(()), |problem| Err(SpawnError::Content(problem)))?;
        given.iter().try_for_each(|(path, value)| self.set_property(id, path, value))?;
        if is_placed {
            // These are in the level, which everybody has.
            self.forget_touches(id);
        }
        Ok(())
    }

    /// From now on, an actor counts as nothing but what it was built like.
    pub(crate) fn forget_touches(&mut self, id: ActorId) {
        let Some(record) = self.actors.get(id) else { return };
        for part in &record.components {
            if let Some(part) = self.components.get_mut(*part) {
                (part.touched, part.moved) = (0, 0);
            }
        }
    }

    /// Whether anything about the actor itself is not as it was built.
    pub(crate) fn is_changed(&self, id: ActorId) -> bool {
        let Some(record) = self.actors.get(id) else { return false };
        record.behavior.as_deref().is_some_and(|actor| mark_of(actor) != record.share.born)
    }

    /// Whether anything about its parts is not as it was built.
    pub(crate) fn is_any_part_changed(&self, id: ActorId) -> bool {
        let Some(record) = self.actors.get(id) else { return false };
        let mut parts = record.components.iter().filter_map(|part| self.components.get(*part));
        record.components.len() > record.share.parts || parts.any(|part| part.touched > 0 || part.moved > 0)
    }

    /// Checks the files that an actor needs and gives it its bodies.
    pub(crate) fn finish_build(&mut self, id: ActorId) -> Result<(), SpawnError> {
        if self.is_probe {
            return Ok(());
        }
        self.check_content(id)?;
        for component in self.actors.get(id).expect("just added").components.clone() {
            self.create_body(component);
        }
        self.actors.get_mut(id).expect("just added").is_built = true;
        Ok(())
    }

    /// Builds an actor anew, where it is and with everything it knows, after
    /// its class has changed.
    pub fn rebuild_actor(&mut self, id: ActorId) -> Result<(), SpawnError> {
        let transform = self.actor_transform(id);
        let Some(record) = self.actors.get_mut(id) else { return Ok(()) };
        if let Some(actor) = &record.behavior {
            record.class = actor.class();
        }
        if let Some(sleep) = &mut record.sleep {
            // It is built anew when it wakes up.
            sleep.parts.clear();
            return Ok(());
        }
        let old = std::mem::take(&mut record.components);
        record.is_built = false;
        // Guests do not have the new files, so for them it is somebody else.
        (record.share.number, record.share.is_placed) = (0, false);
        self.remove_components(old);
        self.build(id, transform)
    }

    /// To be called after [`Assets::refresh`] has found something. Bodies get
    /// the shape of their new models, and actors that are made from files are
    /// built anew.
    pub fn files_changed(&mut self) {
        self.rebuild_bodies();
        for id in self.actor_ids() {
            let mut is_outdated = false;
            self.with_actor(id, |actor, ctx| is_outdated = actor.files_changed(ctx));
            if is_outdated && let Err(error) = self.rebuild_actor(id) {
                ferrum_core::warn!("{}: {error}", self.actor_name(id));
            }
        }
    }

    /// Loads everything an actor names, to find mistakes before they show.
    fn check_content(&self, id: ActorId) -> Result<(), SpawnError> {
        self.content_of(id).iter().try_for_each(|(kind, name)| match *kind {
            "class" => self.classes.create(self.assets(), name).map(drop),
            kind => self.assets().check(kind, name).map_err(SpawnError::Content),
        })
    }

    /// The content that an actor names, as pairs of a kind (such as `mesh`)
    /// and a name.
    pub fn content_of(&self, id: ActorId) -> Vec<(&'static str, String)> {
        let Some(record) = self.actors.get(id) else { return Vec::new() };
        let mut content: Vec<_> = record.behavior.iter().flat_map(|actor| actor.content()).collect();
        let mut look = |object: &dyn Object| {
            for property in object.class().properties.iter().filter(|p| !matches!(p.asset, "" | "actor")) {
                if let Value::Text(name) = (property.get)(object.as_any(), property.name)
                    && !name.is_empty()
                {
                    content.push((property.asset, name));
                }
            }
        };
        record.behavior.iter().for_each(|actor| look(&**actor));
        let parts = record.components.iter().filter_map(|id| self.components.get(*id)?.object.as_ref());
        parts.for_each(|component| look(&**component));
        content
    }

    pub(crate) fn start_actor(&mut self, id: ActorId) {
        if let Some(record) = self.actors.get_mut(id).filter(|r| !r.playing) {
            record.playing = true;
            if !record.share.is_foreign {
                self.with_actor_for(id, self.audience_of(id), |actor, ctx| actor.begin_play(ctx));
            }
        }
    }

    /// The player here controls an actor of the host from now on, so its code
    /// runs here as well.
    pub(crate) fn adopt(&mut self, id: ActorId) {
        if let Some(record) = self.player.pawn.and_then(|pawn| self.actors.get_mut(pawn)) {
            record.share.is_foreign = true;
        }
        let is_applying = std::mem::replace(&mut self.company.is_applying, true);
        self.possess(id);
        self.company.is_applying = is_applying;
        if let Some(record) = self.actors.get_mut(id) {
            record.share.is_foreign = false;
            self.with_actor_for(id, Audience::Nobody, |actor, ctx| actor.begin_play(ctx));
        }
    }

    /// Removes an actor at the end of the frame. Harmless if it is already gone.
    /// Breaks an actor into chunks that fly apart, the way a crate does.
    /// Sticks a mark onto a surface at `place`, facing along `normal`.
    pub fn stamp_decal(&mut self, place: Vec3, normal: Vec3, size: f32, ttl: f32) -> Result<ActorId, SpawnError> {
        let normal = normal.normalize();
        let rotation = Quat::from_rotation_arc(Vec3::Z, normal);
        let id = self.spawn_class(
            "StaticMeshActor",
            "",
            Transform { translation: place + normal * 0.5, rotation, scale: Vec3::ONE },
            &[],
        )?;
        self.add_component_of(
            id,
            "Decal",
            "Decal",
            None,
            Transform::IDENTITY,
            &[("size".to_owned(), Value::Float(f64::from(size))), ("ttl".to_owned(), Value::Float(f64::from(ttl)))],
        )?;
        Ok(id)
    }

    pub fn shatter(&mut self, id: ActorId, pieces: u32, force: f32) {
        let transform = self.actor_transform(id);
        let scale = transform.scale;
        self.destroy(id);
        let pieces = pieces.max(1) as usize;
        let half = scale / (2.0 * (pieces as f32).cbrt());
        for i in 0..pieces {
            let angle = i as f32 * std::f32::consts::TAU / pieces as f32;
            let dir = Vec3::new(angle.cos(), angle.sin(), 0.6 + (i % 3) as f32 * 0.2).normalize();
            let place = transform.translation + dir * scale.length() * 0.25;
            let chunk = self.spawn_class(
                "StaticMeshActor",
                "",
                Transform { translation: place, rotation: transform.rotation, scale: half * 2.0 },
                &[("Mesh.simulate_physics".to_owned(), Value::Bool(true))],
            );
            if let Ok(chunk) = chunk {
                let root = self.actors.get(chunk).map(|record| record.root);
                if let Some(root) = root {
                    if let Some((body, _)) = self.components.get(root).and_then(|part| part.body.clone()) {
                        self.physics.set_velocity(body, dir * force);
                    }
                }
            }
        }
    }

    /// How fast an actor is moving, in units per second.
    pub fn speed_of(&self, actor: ActorId) -> f32 {
        let root = self.actors.get(actor).map(|record| record.root);
        match (root, root.and_then(|root| self.body_of(root))) {
            (Some(_), Some((body, _))) => self.physics.velocity(body).length(),
            _ => 0.0,
        }
    }

    /// The physics body of a component, if it has one.
    pub fn body_of(&self, component: ComponentId) -> Option<(BodyId, BodyKind)> {
        self.components.get(component).and_then(|part| part.body)
    }

    pub fn destroy(&mut self, id: ActorId) {
        // The pawn of a guest runs its code there, but whether it lives is up to
        // the host.
        let is_pawn = || self.is_guest() && !self.company.is_applying && self.is_player(id);
        if self.is_barred(id) || is_pawn() {
            return;
        }
        if let Some(record) = self.actors.get_mut(id) {
            record.doomed = true;
            self.leaving.insert(id);
        }
    }

    fn remove_doomed(&mut self) {
        for id in std::mem::take(&mut self.leaving) {
            if self.actors.get(id).is_some_and(|record| record.playing && !record.share.is_foreign) {
                self.wake_up(id);
                self.with_actor(id, |actor, ctx| actor.end_play(ctx));
            }
            self.remove_actor(id);
        }
    }

    pub(crate) fn remove_actor(&mut self, id: ActorId) {
        self.timers.remove_owned_by(id);
        if self.player.pawn == Some(id) {
            self.player.pawn = None;
        }
        let Some(record) = self.actors.remove(id) else { return };
        if self.playing && record.share.is_placed {
            self.gone.push((record.share.number, record.class, record.name.clone()));
        }
        self.actor_kinds.remove(record.behavior.as_ref().map(|actor| actor.as_any()), id);
        self.busy.remove(&id);
        self.leaving.remove(&id);
        if self.names.get(&record.name) == Some(&id) {
            self.names.remove(&record.name);
        }
        self.remove_components(record.components);
    }

    pub(crate) fn remove_components(&mut self, components: Vec<ComponentId>) {
        for component in components {
            let Some(record) = self.components.get_mut(component) else { continue };
            if let Some(part) = record.object.as_mut() {
                part.end_play(&mut self.physics);
            }
            let Some(record) = self.components.remove(component) else { continue };
            self.news.add(component);
            self.component_kinds.remove(record.object.as_ref().map(|part| part.as_any()), component);
            if let Some((body, _)) = record.body {
                self.physics.remove_body(body);
                self.movers.remove(&component);
            }
            if let Some(joint) = record.object.as_ref().and_then(|part| part.as_any().downcast_ref()) {
                self.forget_joint(joint);
            }
        }
    }

    /// False as soon as [`World::destroy`] was called.
    pub fn is_alive(&self, id: ActorId) -> bool {
        self.actors.get(id).is_some_and(|r| !r.doomed)
    }

    pub fn actor<T: Actor>(&self, id: ActorId) -> Option<&T> {
        self.actors.get(id)?.behavior.as_ref()?.as_any().downcast_ref()
    }

    pub fn actor_mut<T: Actor>(&mut self, id: ActorId) -> Option<&mut T> {
        if self.is_barred(id) {
            return None;
        }
        self.actors.get_mut(id)?.behavior.as_mut()?.as_any_mut().downcast_mut()
    }

    pub fn actors_of_type<T: Actor>(&self) -> impl Iterator<Item = (ActorId, &T)> {
        let found = self.actor_kinds.all::<T>();
        found.filter_map(|id| Some((id, self.actors.get(id)?.behavior.as_ref()?.as_any().downcast_ref()?)))
    }

    /// Living actors, in a stable order.
    pub fn actor_ids(&self) -> Vec<ActorId> {
        self.actors.iter().filter(|(_, r)| !r.doomed).map(|(id, _)| id).collect()
    }

    pub fn actor_count(&self) -> usize {
        self.actors.len()
    }

    pub fn actor_name(&self, id: ActorId) -> &str {
        self.actors.get(id).map_or("(destroyed)", |r| &r.name)
    }

    /// Living actors of a class, by the name that levels use.
    pub fn actors_of_class(&self, class: &str) -> Vec<ActorId> {
        self.actors.iter().filter(|(_, r)| !r.doomed && r.class.name == class).map(|(id, _)| id).collect()
    }

    /// The class with everything that can be set about it.
    pub fn class_of(&self, id: ActorId) -> Option<&'static Class> {
        self.actors.get(id).map(|record| record.class)
    }

    pub fn actor_class(&self, id: ActorId) -> &'static str {
        self.actors.get(id).map_or("(destroyed)", |r| r.class.name)
    }

    pub fn find_actor(&self, name: &str) -> Option<ActorId> {
        self.names.get(name).copied().filter(|id| self.is_alive(*id))
    }

    fn unique_name(&mut self, base: &str) -> String {
        let number = self.numbers.entry(base.to_owned()).or_default();
        loop {
            *number += 1;
            let name = format!("{base}_{number}");
            if !self.names.contains_key(&name) {
                return name;
            }
        }
    }

    pub fn actor_transform(&self, id: ActorId) -> Transform {
        let Some(record) = self.actors.get(id) else { return Transform::IDENTITY };
        record.sleep.as_ref().map_or_else(|| self.component_transform(record.root), |sleep| sleep.transform)
    }

    /// Moves an actor. Kinematic bodies push what is in the way during the next
    /// physics step; use [`World::teleport`] to jump there instead.
    pub fn set_actor_transform(&mut self, id: ActorId, transform: Transform) {
        if self.is_barred(id) {
            return;
        }
        let Some(record) = self.actors.get_mut(id) else { return };
        match &mut record.sleep {
            Some(sleep) => sleep.transform = transform,
            None => {
                let root = record.root;
                self.place_component(root, transform);
            }
        }
    }

    /// Puts an actor somewhere else without travelling there.
    pub fn teleport(&mut self, id: ActorId, transform: Transform) {
        if self.is_barred(id) {
            return;
        }
        if let Some(record) = self.actors.get_mut(id) {
            record.share.jumps = record.share.jumps.wrapping_add(1);
            record.share.drift = Vec3::ZERO;
        }
        self.set_actor_transform(id, transform);
        if self.is_asleep(id) {
            return;
        }
        let components = self.actors.get(id).map(|r| r.components.clone()).unwrap_or_default();
        for component in components {
            let transform = self.component_transform(component);
            if let Some((body, _)) = self.components.get(component).and_then(|c| c.body) {
                self.physics.teleport(body, transform.translation, transform.rotation);
            }
            self.with_component(component, self.company.audience, |object, _| object.teleported());
        }
        if !self.actors.get(id).is_some_and(|record| record.share.is_foreign) {
            self.with_actor(id, |actor, ctx| actor.teleported(ctx));
        }
    }

    /// The first body of an actor that physics or game code moves.
    fn moving_body(&self, id: ActorId) -> Option<BodyId> {
        let bodies = self.components_of(id).iter().filter_map(|id| self.components.get(*id)?.body);
        let mut moving = bodies.filter(|(_, kind)| matches!(kind, BodyKind::Dynamic { .. }) || kind.is_moved_by_code());
        moving.next().map(|(body, _)| body)
    }

    /// Lets a character pass through others that yield as well.
    pub(crate) fn set_yielding(&mut self, id: ActorId, yields: bool) {
        if let Some(body) = self.moving_body(id) {
            self.physics.set_yielding(body, yields);
        }
    }

    /// How fast physics moves an actor, in cm/s.
    pub fn actor_velocity(&self, id: ActorId) -> Vec3 {
        self.moving_body(id).map_or(Vec3::ZERO, |body| self.physics.velocity(body))
    }

    /// Only for actors that physics moves.
    pub fn set_actor_velocity(&mut self, id: ActorId, velocity: Vec3) {
        if self.is_barred(id) {
            return;
        }
        self.wake_up(id);
        if let Some(body) = self.moving_body(id) {
            self.physics.set_velocity(body, velocity);
        }
    }

    /// Gives an actor that physics moves a push at its centre, in kg·cm/s.
    pub fn push_actor(&mut self, id: ActorId, impulse: Vec3) {
        self.push_actor_at(id, impulse, None);
    }

    /// The same at some other place, which turns the actor as well.
    pub fn push_actor_at(&mut self, id: ActorId, impulse: Vec3, place: Option<Vec3>) {
        if self.is_barred(id) {
            return;
        }
        self.wake_up(id);
        if let Some(body) = self.moving_body(id)
            && let Some((middle, _)) = self.physics.pose(body)
        {
            self.physics.add_impulse_at(body, impulse, place.unwrap_or(middle));
        }
    }

    /// Marks an actor as a thing of the moment, that does not belong into the
    /// level file.
    pub fn forget_when_saving(&mut self, id: ActorId) {
        if let Some(record) = self.actors.get_mut(id) {
            record.transient = true;
        }
    }

    // ---- Components ----

    pub(crate) fn add_component(
        &mut self,
        owner: ActorId,
        name: &str,
        object: Box<dyn Component>,
        parent: ComponentId,
        relative: Transform,
    ) -> ComponentId {
        let root = self.actors.get(owner).expect("components are added to living actors").root;
        let parent = if self.components.contains(parent) { parent } else { root };
        let ticks = object.tick_group().is_some();
        let id = self.components.insert(ComponentRecord {
            name: name.to_owned(),
            owner,
            parent,
            children: Vec::new(),
            relative,
            object: Some(object),
            body: None,
            touched: self.frame + 1,
            moved: self.frame + 1,
        });
        if let Some(parent) = self.components.get_mut(parent) {
            parent.children.push(id);
        }
        if let Some(part) = self.components.get(id).and_then(|record| record.object.as_ref()) {
            self.component_kinds.add(part.as_any(), id);
        }
        self.news.add(id);
        self.busy.extend(ticks.then_some(owner));
        let record = self.actors.get_mut(owner).expect("checked above");
        if record.components.is_empty() {
            record.root = id;
        }
        record.components.push(id);
        id
    }

    /// Adds a component by the name of its class. Without a parent it is
    /// attached to the root.
    pub fn add_component_of(
        &mut self,
        owner: ActorId,
        class: &str,
        name: &str,
        parent: Option<ComponentId>,
        relative: Transform,
        properties: &[(String, Value)],
    ) -> Result<ComponentId, SpawnError> {
        self.wake_up(owner);
        let mut object = self.classes.create_component(class)?;
        for (property, value) in properties {
            object.set_property(property, value).map_err(SpawnError::Property)?;
        }
        let Some(record) = self.actors.get(owner) else {
            return Err(SpawnError::Content("the actor is gone".to_owned()));
        };
        let is_built = record.is_built;
        let id = self.add_component(owner, name, object, parent.unwrap_or_default(), relative);
        if is_built {
            self.check_content(owner)?;
            self.create_body(id);
        }
        Ok(id)
    }

    /// Parts of an actor, in the order in which they were added.
    pub fn components_of(&self, actor: ActorId) -> &[ComponentId] {
        self.actors.get(actor).map_or(&[], |record| &record.components)
    }

    pub fn component_named(&self, actor: ActorId, name: &str) -> Option<ComponentId> {
        self.components_of(actor).iter().copied().find(|id| self.component_name(*id) == name)
    }

    pub fn component_name(&self, id: ComponentId) -> &str {
        self.components.get(id).map_or("(destroyed)", |record| &record.name)
    }

    pub fn component_owner(&self, id: ComponentId) -> Option<ActorId> {
        self.components.get(id).map(|record| record.owner)
    }

    /// None while the code of the component runs.
    pub fn component_class(&self, id: ComponentId) -> Option<&'static Class> {
        self.components.get(id)?.object.as_ref().map(|object| object.class())
    }

    fn create_body(&mut self, id: ComponentId) {
        let transform = self.component_transform(id);
        let Some(record) = self.components.get_mut(id) else { return };
        let collision = record.object.as_ref().and_then(|o| o.collision(transform.scale, &self.solids));
        let Some(mut collision) = collision else { return };
        if self.actors.get(record.owner).is_some_and(|actor| actor.share.is_foreign) {
            collision.kind = collision.kind.as_puppet();
        }
        let body = self.physics.add_body(&BodyDesc {
            shape: collision.shape,
            kind: collision.kind,
            position: transform.translation,
            rotation: transform.rotation,
            friction: collision.friction,
            restitution: collision.restitution,
            owner: record.owner.to_bits(),
        });
        record.body = Some((body, collision.kind));
        if collision.kind != BodyKind::Static {
            self.movers.insert(id);
        }
    }

    /// Makes collision follow models that were changed on disk.
    pub fn rebuild_bodies(&mut self) {
        let all: Vec<_> = self.components.iter().filter(|(_, r)| r.body.is_some()).map(|(id, _)| id).collect();
        for id in all {
            self.rebuild_body(id);
        }
    }

    /// Makes collision follow a component whose size or shape has changed.
    pub fn rebuild_body(&mut self, id: ComponentId) {
        let body = self.components.get_mut(id).and_then(|r| r.body.take());
        if let Some((body, _)) = body {
            self.physics.remove_body(body);
            self.movers.remove(&id);
        }
        self.create_body(id);
    }

    pub fn component<T: Component>(&self, id: Handle<T>) -> Option<&T> {
        self.components.get(id.cast())?.object.as_ref()?.as_any().downcast_ref()
    }

    pub fn component_mut<T: Component>(&mut self, id: Handle<T>) -> Option<&mut T> {
        if self.is_guest() && self.component_owner(id.cast()).is_some_and(|owner| self.is_barred(owner)) {
            return None;
        }
        self.touch(id.cast());
        self.components.get_mut(id.cast())?.object.as_mut()?.as_any_mut().downcast_mut()
    }

    /// Remembers that a part may not be the same after this. Guests find out by
    /// themselves what things look like.
    pub(crate) fn touch(&mut self, id: ComponentId) {
        let (showing, now) = (self.company.showing, self.frame + 1);
        self.news.add(id);
        if let Some(part) = self.components.get_mut(id).filter(|part| showing != Some(part.owner)) {
            part.touched = now;
        }
    }

    pub fn components_of_type<T: Component>(&self) -> impl Iterator<Item = (ComponentId, ActorId, &T)> {
        self.component_kinds.all::<T>().filter_map(|id| {
            let record = self.components.get(id)?;
            Some((id, record.owner, record.object.as_ref()?.as_any().downcast_ref()?))
        })
    }

    /// The first component of type `T` on an actor.
    pub fn find_component<T: Component>(&self, actor: ActorId) -> Option<Handle<T>> {
        let components = &self.actors.get(actor)?.components;
        components.iter().map(|id| id.cast::<T>()).find(|id| self.component(*id).is_some())
    }

    pub fn root_component(&self, actor: ActorId) -> ComponentId {
        self.actors.get(actor).map(|r| r.root).unwrap_or_default()
    }

    pub fn component_children(&self, id: ComponentId) -> &[ComponentId] {
        self.components.get(id).map_or(&[], |r| &r.children)
    }

    /// The component a part is attached to, or a null handle for a root.
    pub(crate) fn component_parent(&self, id: ComponentId) -> ComponentId {
        self.components.get(id).map_or(ComponentId::default(), |record| record.parent)
    }

    /// World transform of a component.
    pub fn component_transform(&self, id: ComponentId) -> Transform {
        let Some(record) = self.components.get(id) else { return Transform::IDENTITY };
        let mut transform = record.relative;
        let mut parent = record.parent;
        let has_drift = self.is_guest() && self.components.contains(parent);
        while let Some(record) = self.components.get(parent) {
            transform = transform.then(&record.relative);
            parent = record.parent;
        }
        if has_drift {
            transform.translation += self.drift_of(record.owner);
        }
        transform
    }

    /// Which parts of actors may not be as they were. Whatever is attached to
    /// them is not mentioned, see [`World::component_children`].
    pub fn news(&self) -> &News {
        &self.news
    }

    pub(crate) fn tell_of(&mut self, part: ComponentId) {
        self.news.add(part);
    }

    /// To be called when an actor is shown at another place, though it did not
    /// move.
    pub(crate) fn tell_of_drift(&mut self, id: ActorId) {
        if let Some(record) = self.actors.get(id) {
            record.components.iter().for_each(|part| self.news.add(*part));
        }
    }

    /// How far the parts of an actor are shown from where they are.
    fn drift_of(&self, id: ActorId) -> Vec3 {
        self.actors.get(id).map_or(Vec3::ZERO, |record| record.share.drift)
    }

    /// Where a component is, seen from the one it is attached to.
    pub fn relative_transform(&self, id: ComponentId) -> Transform {
        self.components.get(id).map_or(Transform::IDENTITY, |record| record.relative)
    }

    pub fn set_relative_transform(&mut self, id: ComponentId, relative: Transform) {
        if self.is_guest() && self.component_owner(id).is_some_and(|owner| self.is_barred(owner)) {
            return;
        }
        let (showing, now) = (self.company.showing, self.frame + 1);
        self.news.add(id);
        if let Some(record) = self.components.get_mut(id) {
            record.relative = relative;
            if showing != Some(record.owner) {
                record.moved = now;
            }
        }
    }

    /// Moves a component to a world transform, whatever it is attached to.
    pub fn place_component(&mut self, id: ComponentId, mut transform: Transform) {
        let Some((owner, parent)) = self.components.get(id).map(|r| (r.owner, r.parent)) else { return };
        let relative = match self.components.get(parent) {
            Some(record) => {
                // The root itself has no drift, but its parts do.
                if self.is_guest() && !self.components.contains(record.parent) {
                    transform.translation -= self.drift_of(owner);
                }
                transform.relative_to(&self.component_transform(parent))
            }
            None => transform,
        };
        self.set_relative_transform(id, relative);
    }

    // ---- Properties ----

    /// Reads `property` or `Component.property`.
    pub fn property(&self, actor: ActorId, path: &str) -> Option<Value> {
        let record = self.actors.get(actor)?;
        match (path.split_once('.'), &record.sleep) {
            (None, _) => record.behavior.as_ref()?.get_property(path),
            (Some((component, property)), None) => {
                self.component_property(self.component_named(actor, component)?, property)
            }
            (Some((component, property)), Some(sleep)) => {
                let given = || record.given.iter().find(|(name, _)| name == path).map(|(_, value)| value);
                sleep.value(component, property).or_else(given).cloned()
            }
        }
    }

    pub fn component_property(&self, id: ComponentId, property: &str) -> Option<Value> {
        self.components.get(id)?.object.as_ref()?.get_property(property)
    }

    /// Writes `property` or `Component.property`.
    pub fn set_property(&mut self, actor: ActorId, path: &str, value: &Value) -> Result<(), SpawnError> {
        if self.is_barred(actor) {
            return Ok(());
        }
        let missing = |known: Vec<String>| SpawnError::UnknownComponent { path: path.to_owned(), known };
        if path.contains('.') {
            self.wake_up(actor);
        }
        let record = self.actors.get_mut(actor).ok_or_else(|| missing(Vec::new()))?;
        let Some((component, property)) = path.split_once('.') else {
            let behavior = record.behavior.as_mut().ok_or_else(|| missing(Vec::new()))?;
            return behavior.set_property(path, value).map_err(SpawnError::Property);
        };
        match self.component_named(actor, component) {
            Some(id) => self.set_component_property(id, property, value),
            None => {
                let known = self.components_of(actor).iter().map(|id| self.component_name(*id).to_owned());
                Err(missing(known.collect()))
            }
        }
    }

    /// Shows or hides all meshes, lamps, effects and labels of an actor. What is
    /// solid stays solid.
    pub fn set_visible(&mut self, actor: ActorId, visible: bool) {
        self.wake_up(actor);
        for part in self.components_of(actor).to_vec() {
            if self.component_property(part, "visible").is_some_and(|now| now != Value::Bool(visible)) {
                let _ = self.set_component_property(part, "visible", &Value::Bool(visible));
            }
        }
    }

    /// Whether any part of an actor can be seen, if somebody looks.
    pub fn is_visible(&self, actor: ActorId) -> bool {
        self.components_of(actor)
            .iter()
            .any(|part| self.component_property(*part, "visible") == Some(Value::Bool(true)))
    }

    /// Bodies follow, if the property is about them.
    pub fn set_component_property(&mut self, id: ComponentId, name: &str, value: &Value) -> Result<(), SpawnError> {
        if self.is_guest() && self.component_owner(id).is_some_and(|owner| self.is_barred(owner)) {
            return Ok(());
        }
        self.touch(id);
        let Some((owner, object)) = self.components.get_mut(id).and_then(|c| Some((c.owner, c.object.as_mut()?)))
        else {
            return Err(SpawnError::UnknownComponent { path: name.to_owned(), known: Vec::new() });
        };
        let before = object.get_property(name);
        object.set_property(name, value).map_err(SpawnError::Property)?;
        let is_about_body = is_about_body(object.class(), name);
        let has_changed = is_about_body && before != object.get_property(name);
        if has_changed && self.actors.get(owner).is_some_and(|actor| actor.is_built) {
            self.rebuild_body(id);
        }
        Ok(())
    }

    // ---- Running user code ----

    /// Asks an actor for something by name. What it does is up to its class.
    pub fn send(&mut self, id: ActorId, name: &str, value: Option<&Value>) {
        if self.is_barred(id) {
            return;
        }
        self.wake_up(id);
        self.with_actor(id, |actor, ctx| actor.message(ctx, name, value));
    }

    /// Runs `f` on an actor with the rest of the world borrowed through `Ctx`.
    /// Does nothing if the actor is gone or already running further up the stack.
    pub(crate) fn with_actor(&mut self, id: ActorId, f: impl FnOnce(&mut dyn Actor, &mut Ctx)) {
        self.with_actor_for(id, Audience::All, f);
    }

    /// The same, if not everybody has to be told about the sounds that it makes.
    fn with_actor_for(&mut self, id: ActorId, audience: Audience, f: impl FnOnce(&mut dyn Actor, &mut Ctx)) {
        let Some(mut actor) = self.actors.get_mut(id).and_then(|r| r.behavior.take()) else { return };
        let before = self.take_seat(id, audience);
        f(&mut *actor, &mut Ctx { world: self, actor: id });
        self.leave_seat(before);
        if let Some(record) = self.actors.get_mut(id) {
            record.behavior = Some(actor);
        }
    }

    fn with_component(&mut self, id: ComponentId, audience: Audience, f: impl FnOnce(&mut dyn Component, &mut Ctx)) {
        let Some(record) = self.components.get_mut(id) else { return };
        let owner = record.owner;
        let Some(mut object) = record.object.take() else { return };
        let before = self.take_seat(owner, audience);
        f(&mut *object, &mut Ctx { world: self, actor: owner });
        self.leave_seat(before);
        if let Some(record) = self.components.get_mut(id) {
            record.object = Some(object);
        }
    }
}

/// Whether a property of a part decides about its body.
pub(crate) fn is_about_body(class: &Class, name: &str) -> bool {
    class.property(name).is_some_and(|property| {
        matches!(property.category, "Collision" | "Physics" | "Shape") || matches!(property.asset, "mesh" | "terrain")
    })
}

/// A number that stands for some bytes: FNV-1a by Fowler, Noll and Vo.
pub(crate) fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01B3))
}

/// Stands for everything that others have to know about an actor itself.
fn mark_of(actor: &dyn Actor) -> u64 {
    let mut out = Writer::default();
    for field in actor.class().fields {
        (field.pack)(actor.as_any(), field.name, &mut out);
    }
    fnv(&out.bytes)
}

#[derive(Debug)]
pub enum SpawnError {
    UnknownClass {
        class: String,
        known: Vec<&'static str>,
    },
    UnknownComponent {
        path: String,
        known: Vec<String>,
    },
    Property(PropertyError),
    /// A file is missing or has mistakes.
    Content(String),
}

impl fmt::Display for SpawnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownClass { class, known } => write!(f, "no class `{class}`; known: {}", known.join(", ")),
            Self::UnknownComponent { path, known } => {
                write!(f, "`{path}` names no component; components: {}", known.join(", "))
            }
            Self::Property(error) => error.fmt(f),
            Self::Content(error) => f.write_str(error),
        }
    }
}

impl error::Error for SpawnError {}
