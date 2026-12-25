//! Several players in one world.
//!
//! The game runs on one computer, the host. All others are guests: they show
//! what happens there, and tell it what their players do.
//!
//! Most code of a game does not have to know. While the code of a pawn runs,
//! [`World::player`] and [`World::input`] are those of the player who controls
//! it, and what it writes into [`World::ui`] is for that player alone. Only
//! code that is about all players has to look for them: [`World::pawns`],
//! [`World::is_player`].
//!
//! The code of a pawn also runs on the computer of its player, so that nobody
//! has to wait for an answer to a key. There, everything that it does to others
//! is left to the host.

use ferrum_core::{Rotator, Transform, Vec3};
use ferrum_physics::Shape;
use ferrum_ui::Part;

use crate::{ActorId, PlayerController, PlayerInput, SoundId, SoundPlace, World, actors::PlayerStart};

/// The other players, and whose code is running.
#[derive(Default)]
pub(crate) struct Company {
    pub part: Part,
    /// Everybody but the player at this computer. While the code of one of
    /// their pawns runs, the two have changed places.
    pub others: Vec<(PlayerController, PlayerInput)>,
    /// Nobody plays at this computer, it only serves the others.
    pub is_empty_seat: bool,
    /// Who has to be told about sounds and effects.
    pub audience: Audience,
    /// What they have to be told, and when that was.
    pub cues: Vec<(f64, Audience, Cue)>,
    /// The host has said what is so.
    pub is_applying: bool,
    /// Whose code runs that only changes what it looks like. Every computer
    /// does that by itself.
    pub showing: Option<ActorId>,
    /// The past is done over.
    pub is_replaying: bool,
    /// A saved game goes on, which may be far away from the start of the level.
    /// Whoever joins begins next to the host.
    pub is_late: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Audience {
    #[default]
    All,
    /// This player's computer runs the same code.
    Except(u32),
    /// Every computer runs it.
    Nobody,
}

/// Something that is seen or heard for a moment.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cue {
    Sound { id: SoundId, name: String, place: SoundPlace, surface: String },
    Effect { name: String, place: Transform },
}

/// How things were before the code of an actor ran.
pub(crate) struct Before {
    /// Who has changed places with the player here.
    seat: Option<usize>,
    voice: Option<u32>,
    audience: Audience,
}

/// Room that a pawn needs at the start, in cm.
const ELBOW_ROOM: f32 = 130.0;

impl World {
    // ---- For games ----

    /// Whether this computer runs the game for others, or sees what another one
    /// does.
    pub fn part(&self) -> Part {
        self.company.part
    }

    pub(crate) fn is_guest(&self) -> bool {
        self.company.part == Part::Guest
    }

    pub(crate) fn is_host(&self) -> bool {
        self.company.part == Part::Host
    }

    /// Everybody who plays, by their number.
    pub fn players(&self) -> Vec<&PlayerController> {
        let here = (!self.company.is_empty_seat).then_some(&self.player);
        let mut players: Vec<_> = self.company.others.iter().map(|(player, _)| player).chain(here).collect();
        players.sort_by_key(|player| player.id);
        players
    }

    /// What the players control.
    pub fn pawns(&self) -> Vec<ActorId> {
        self.players().iter().filter_map(|player| player.pawn).collect()
    }

    /// Who controls an actor.
    pub fn player_of(&self, actor: ActorId) -> Option<&PlayerController> {
        let others = self.company.others.iter().map(|(player, _)| player);
        others.chain([&self.player]).find(|player| player.pawn == Some(actor))
    }

    /// Whether any player controls it.
    pub fn is_player(&self, actor: ActorId) -> bool {
        self.player_of(actor).is_some()
    }

    /// Whether it is the pawn of somebody who plays at another computer.
    pub(crate) fn is_visitor(&self, actor: ActorId) -> bool {
        self.company.others.iter().any(|(player, _)| player.pawn == Some(actor))
    }

    /// The pawn that is closest to a place.
    pub fn nearest_pawn(&self, place: Vec3) -> Option<ActorId> {
        let far = |id: &ActorId| self.actor_transform(*id).translation.distance_squared(place);
        self.pawns().into_iter().min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Runs code as if it were that of a pawn: `player` and `input` are those
    /// of its player, and the interface shows only them what is said.
    pub fn as_player<T>(&mut self, pawn: ActorId, work: impl FnOnce(&mut World) -> T) -> T {
        let before = self.take_seat(pawn, self.company.audience);
        let result = work(self);
        self.leave_seat(before);
        result
    }

    /// While this is true, a guest does the last moments over, because they
    /// went differently at the host. Sounds, effects and timers do nothing.
    pub fn is_replaying(&self) -> bool {
        self.company.is_replaying
    }

    // ---- Whose code runs ----

    /// Has to be followed by [`World::leave_seat`].
    pub(crate) fn take_seat(&mut self, actor: ActorId, audience: Audience) -> Before {
        if self.company.part == Part::Alone {
            return Before { seat: None, voice: None, audience };
        }
        let seat = self.company.others.iter().position(|(player, _)| player.pawn == Some(actor));
        if let Some(seat) = seat {
            self.change_places(seat);
        }
        let is_pawn = self.player.pawn == Some(actor);
        let voice = self.ui.speak_to(is_pawn.then_some(self.player.id));
        Before { seat, voice, audience: std::mem::replace(&mut self.company.audience, audience) }
    }

    pub(crate) fn leave_seat(&mut self, before: Before) {
        if self.company.part == Part::Alone {
            return;
        }
        self.ui.speak_to(before.voice);
        self.company.audience = before.audience;
        if let Some(seat) = before.seat {
            self.change_places(seat);
        }
    }

    fn change_places(&mut self, seat: usize) {
        let (player, input) = &mut self.company.others[seat];
        std::mem::swap(player, &mut self.player);
        std::mem::swap(input, &mut self.input);
    }

    /// Whether code must leave an actor alone, because it lives at the host and
    /// is only shown here.
    pub(crate) fn is_barred(&self, actor: ActorId) -> bool {
        self.is_guest()
            && !self.company.is_applying
            && self.company.showing != Some(actor)
            && self.actors.get(actor).is_some_and(|record| record.share.is_foreign)
    }

    /// Lets the others hear and see it as well.
    pub(crate) fn tell(&mut self, cue: impl FnOnce() -> Cue) {
        if self.is_host() && self.company.audience != Audience::Nobody {
            self.company.cues.push((self.time(), self.company.audience, cue()));
        }
    }

    // ---- For the network ----

    pub(crate) fn set_part(&mut self, part: Part, here: u32, name: &str) {
        let Company { is_empty_seat, is_late, .. } = self.company;
        self.company = Company { part, is_empty_seat, is_late, ..Company::default() };
        (self.player.id, self.player.name) = (here, name.to_owned());
        self.ui.take_part(part, here);
    }

    /// The player with a number, who sits somewhere else.
    pub(crate) fn other(&mut self, id: u32) -> Option<&mut (PlayerController, PlayerInput)> {
        self.company.others.iter_mut().find(|(player, _)| player.id == id)
    }

    /// Brings somebody into the game, with a pawn of their own.
    pub(crate) fn add_player(&mut self, id: u32, name: &str) {
        let player = PlayerController { id, name: name.to_owned(), ..PlayerController::default() };
        self.company.others.push((player, PlayerInput::default()));
        let seat = self.company.others.len() - 1;
        self.change_places(seat);
        let voice = self.ui.speak_to(Some(id));
        self.spawn_player();
        self.ui.speak_to(voice);
        self.change_places(seat);
    }

    pub(crate) fn remove_player(&mut self, id: u32) {
        let Some(seat) = self.company.others.iter().position(|(player, _)| player.id == id) else { return };
        let (player, _) = self.company.others.remove(seat);
        if let Some(pawn) = player.pawn {
            self.destroy(pawn);
        }
        self.ui.forget_player(id);
    }

    // ---- Where players begin ----

    /// Brings everybody to the player at this computer, who goes on with a
    /// saved game.
    pub(crate) fn gather(&mut self) {
        self.company.is_late = true;
        let visitors = self.company.others.iter().filter_map(|(player, _)| Some((player.id, player.pawn?)));
        for (player, pawn) in visitors.collect::<Vec<_>>() {
            let (place, _) = self.player_start(player);
            self.teleport(pawn, place);
        }
    }

    /// Where the pawn of a player appears, upright, and where it looks from
    /// there. Levels can have several starts, and a pawn that already stands
    /// there is not in the way.
    pub(crate) fn player_start(&self, player: u32) -> (Transform, Rotator) {
        let players = self.players();
        let host = players.iter().find(|host| host.id == 0 && player != 0 && self.company.is_late);
        let start = host.and_then(|host| host.pawn).unwrap_or_else(|| {
            let starts: Vec<_> = self.actors_of_type::<PlayerStart>().map(|(id, _)| id).collect();
            starts.get(player as usize % starts.len().max(1)).copied().unwrap_or_default()
        });
        let is_there = self.actors.get(start).is_some();
        let start = if is_there { self.actor_transform(start) } else { Transform::at(Vec3::Z * 100.0) };
        let view = start.rotator();
        let upright = Transform::at(start.translation).with_rotation(Rotator::from_yaw(view.yaw));
        let taken: Vec<_> = players.iter().filter(|other| other.id != player).filter_map(|other| other.pawn).collect();
        let taken: Vec<_> = taken.iter().map(|pawn| self.actor_transform(*pawn).translation).collect();
        let (forward, right) = (upright.rotation * Vec3::X, upright.rotation * Vec3::Y);
        let steps = [0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0];
        let places = [0.0, -1.0, 1.0]
            .iter()
            .flat_map(|along| steps.iter().map(move |across| (forward * *along + right * *across) * ELBOW_ROOM));
        let is_free = |offset: &Vec3| {
            let place = upright.translation + *offset;
            let is_reached = || {
                let body = Shape::Sphere { radius: 40.0 };
                self.physics
                    .sweep(body, upright.translation + Vec3::Z * 20.0, *offset, None)
                    .is_none_or(|hit| self.is_player(ActorId::from_bits(hit.owner)))
            };
            taken.iter().all(|other| other.distance(place) > ELBOW_ROOM * 0.8) && is_reached()
        };
        let offset = places.into_iter().find(is_free).unwrap_or_default();
        (Transform { translation: upright.translation + offset, ..upright }, view)
    }
}
