//! What host and guests say to each other.

use ferrum_core::{Name, Quat, Reader, Rotator, Transform, Vec2, Vec3, Writer};
use ferrum_object::Pack;
use ferrum_ui::{Data, Datum};

use super::{
    Venue,
    pack::{Place, Ride},
};
use crate::{ActionState, Music};

/// Times travel as whole numbers of so many per second.
const TICKS: f64 = 4096.0;

pub(super) fn pack_time(time: f64) -> u32 {
    (time * TICKS).round() as u32
}

pub(super) fn unpack_time(ticks: u32) -> f64 {
    f64::from(ticks) / TICKS
}

/// Something about one of the players.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlayerCard {
    pub id: u32,
    pub name: String,
    /// The number of their pawn, 0 for none.
    pub pawn: u32,
}

/// A sound or an effect.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Moment {
    Sound { name: String, source: Source, volume: f32, pitch: f32 },
    Effect(String, Transform),
}

/// Where a sound comes from.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Source {
    Everywhere,
    /// With the surface that was hit.
    At(Vec3, String),
    /// A part of the actor with this number.
    On(u32, usize),
}

/// Added to the kind of a sound that is not as loud or as high as its file says.
const IS_TUNED: u8 = 8;

/// Messages of the host that must not get lost.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum FromHost {
    /// Go to this level. Nothing else is said until the guest is there.
    Level {
        epoch: u8,
        player: u32,
        venue: Venue,
    },
    /// These actors are no more.
    Gone(u32, Vec<u32>),
    Moment(u32, Moment),
    /// What the game says to the interface: new values, and names that have
    /// none any more.
    Values(Data, Vec<String>),
    Shown(String, bool),
    Players(Vec<PlayerCard>),
    Music(Music),
    /// The game has turned the view of the player.
    View(Rotator),
    /// A field that is too long to be sent with others: when, of which actor,
    /// which, and what.
    Field(u32, u32, usize, Vec<u8>),
}

/// Messages of a guest that must not get lost.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum FromGuest {
    /// The level is loaded.
    Ready(u8),
    /// A button with `Call` was pressed.
    Called(String),
    /// A value was changed by hand.
    Typed(String, Datum),
    Closed(String),
}

fn pack_vec(value: Vec3, out: &mut Writer) {
    value.pack(out);
}

fn read<T: Pack + Default>(input: &mut Reader) -> Option<T> {
    let mut value = T::default();
    value.unpack(input)?;
    Some(value)
}

fn read_text(input: &mut Reader) -> Option<String> {
    input.text().map(str::to_owned)
}

fn read_number(input: &mut Reader) -> Option<u32> {
    input.count()?.try_into().ok()
}

/// A list of things, none of which is shorter than a byte.
fn read_list<T>(input: &mut Reader, mut item: impl FnMut(&mut Reader) -> Option<T>) -> Option<Vec<T>> {
    let length = input.size().filter(|length| *length <= input.rest.len())?;
    (0..length).map(|_| item(input)).collect()
}

impl Moment {
    fn pack(&self, out: &mut Writer) {
        match self {
            Self::Sound { name, source, volume, pitch } => {
                let is_tuned = (*volume, *pitch) != (0.0, 1.0);
                let kind = match source {
                    Source::Everywhere => 0,
                    Source::At(..) => 1,
                    Source::On(..) => 2,
                };
                out.u8(kind | if is_tuned { IS_TUNED } else { 0 });
                out.text(name);
                match source {
                    Source::Everywhere => {}
                    Source::At(place, surface) => {
                        pack_vec(*place, out);
                        out.text(surface);
                    }
                    Source::On(number, part) => {
                        out.count(u64::from(*number));
                        out.count(*part as u64);
                    }
                }
                if is_tuned {
                    out.f32(*volume);
                    out.f32(*pitch);
                }
            }
            Self::Effect(name, transform) => {
                out.u8(3);
                out.text(name);
                Place { transform: *transform, jumps: 0 }.pack(out);
            }
        }
    }

    fn unpack(input: &mut Reader) -> Option<Self> {
        let (kind, name) = (input.u8()?, read_text(input)?);
        let source = match kind & !IS_TUNED {
            0 => Source::Everywhere,
            1 => Source::At(read(input)?, read_text(input)?),
            2 => Source::On(read_number(input)?, input.size()?),
            3 => return Some(Self::Effect(name, Place::unpack(input)?.transform)),
            _ => return None,
        };
        let is_tuned = kind & IS_TUNED != 0;
        let (volume, pitch) = if is_tuned { (input.f32()?, input.f32()?) } else { (0.0, 1.0) };
        Some(Self::Sound { name, source, volume, pitch })
    }
}

impl FromHost {
    pub fn pack(&self) -> Vec<u8> {
        let mut out = Writer::default();
        match self {
            Self::Level { epoch, player, venue } => {
                out.u8(0);
                out.u8(*epoch);
                out.count(u64::from(*player));
                out.text(&venue.name);
                out.u64(venue.fingerprint);
                out.flag(venue.text.is_some());
                venue.text.iter().for_each(|text| out.text(text));
            }
            Self::Gone(time, numbers) => {
                out.u8(1);
                out.u32(*time);
                out.count(numbers.len() as u64);
                numbers.iter().for_each(|number| out.count(u64::from(*number)));
            }
            Self::Moment(time, moment) => {
                out.u8(2);
                out.u32(*time);
                moment.pack(&mut out);
            }
            Self::Values(changed, gone) => {
                out.u8(3);
                changed.pack(&mut out);
                out.count(gone.len() as u64);
                gone.iter().for_each(|name| out.text(name));
            }
            Self::Shown(widget, is_shown) => {
                out.u8(4);
                out.text(widget);
                out.flag(*is_shown);
            }
            Self::Players(players) => {
                out.u8(5);
                out.count(players.len() as u64);
                for player in players {
                    out.count(u64::from(player.id));
                    out.text(&player.name);
                    out.count(u64::from(player.pawn));
                }
            }
            Self::Music(music) => {
                out.u8(6);
                out.text(music.song.as_str());
                [music.intensity, music.volume, music.fade].iter().for_each(|number| out.f32(*number));
            }
            Self::View(rotation) => {
                out.u8(7);
                rotation.pack(&mut out);
            }
            Self::Field(time, number, index, bytes) => {
                out.u8(8);
                out.u32(*time);
                out.count(u64::from(*number));
                out.count(*index as u64);
                out.block(bytes);
            }
        }
        out.bytes
    }

    pub fn unpack(bytes: &[u8]) -> Option<Self> {
        let input = &mut Reader::new(bytes);
        Some(match input.u8()? {
            0 => {
                let (epoch, player) = (input.u8()?, read_number(input)?);
                let (name, fingerprint) = (read_text(input)?, input.u64()?);
                let text = if input.flag()? { Some(read_text(input)?) } else { None };
                Self::Level { epoch, player, venue: Venue { name, text, fingerprint } }
            }
            1 => Self::Gone(input.u32()?, read_list(input, read_number)?),
            2 => Self::Moment(input.u32()?, Moment::unpack(input)?),
            3 => Self::Values(read(input)?, read_list(input, read_text)?),
            4 => Self::Shown(read_text(input)?, input.flag()?),
            5 => Self::Players(read_list(input, |input| {
                Some(PlayerCard { id: read_number(input)?, name: read_text(input)?, pawn: read_number(input)? })
            })?),
            6 => Self::Music(Music {
                song: Name::new(input.text()?),
                intensity: input.f32()?,
                volume: input.f32()?,
                fade: input.f32()?,
            }),
            7 => Self::View(read(input)?),
            8 => Self::Field(input.u32()?, read_number(input)?, input.size()?, input.block()?.to_vec()),
            _ => return None,
        })
    }
}

impl FromGuest {
    pub fn pack(&self) -> Vec<u8> {
        let mut out = Writer::default();
        match self {
            Self::Ready(epoch) => {
                out.u8(0);
                out.u8(*epoch);
            }
            Self::Called(name) => {
                out.u8(1);
                out.text(name);
            }
            Self::Typed(name, value) => {
                out.u8(2);
                out.text(name);
                value.pack(&mut out);
            }
            Self::Closed(widget) => {
                out.u8(3);
                out.text(widget);
            }
        }
        out.bytes
    }

    pub fn unpack(bytes: &[u8]) -> Option<Self> {
        let input = &mut Reader::new(bytes);
        Some(match input.u8()? {
            0 => Self::Ready(input.u8()?),
            1 => Self::Called(read_text(input)?),
            2 => Self::Typed(read_text(input)?, read(input)?),
            3 => Self::Closed(read_text(input)?),
            _ => return None,
        })
    }
}

// ---- What may get lost ----

/// The pawn of a guest, as the host sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Own {
    /// Its number, 0 for none.
    pub number: u32,
    /// The last command that it has carried out.
    pub done: u32,
    pub jumps: u8,
    /// Exactly where it is.
    pub place: Vec3,
    pub rotation: Quat,
    pub ride: Option<Ride>,
}

/// What the host tells of one actor.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Record {
    pub number: u32,
    /// For actors that do not come with the level: their class and name.
    pub birth: Option<(String, String)>,
    pub fields: Vec<NewField>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct NewField {
    /// Number of the spot.
    pub index: usize,
    pub is_place: bool,
    /// Whether this goes on with a movement that has begun before.
    pub is_moving: bool,
    pub bytes: Vec<u8>,
}

/// The beginning of every payload of the host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Heading {
    pub epoch: u8,
    pub time: u32,
    pub own: Option<Own>,
}

impl Heading {
    pub fn pack(&self, out: &mut Writer) {
        out.u8(self.epoch);
        out.u32(self.time);
        out.count(self.own.map_or(0, |own| own.number.into()));
        let Some(own) = self.own else { return };
        out.count(u64::from(own.done));
        out.u8(own.jumps);
        pack_vec(own.place, out);
        own.rotation.pack(out);
        out.count(own.ride.map_or(0, |ride| ride.number.into()));
        if let Some(ride) = own.ride {
            out.count(ride.part as u64);
            pack_vec(ride.offset, out);
        }
    }

    pub fn unpack(input: &mut Reader) -> Option<Self> {
        let (epoch, time, number) = (input.u8()?, input.u32()?, read_number(input)?);
        if number == 0 {
            return Some(Self { epoch, time, own: None });
        }
        let (done, jumps, place) = (read_number(input)?, input.u8()?, read(input)?);
        let rotation = read(input)?;
        let carrier = read_number(input)?;
        let ride = match carrier {
            0 => None,
            number => Some(Ride { number, part: input.size()?, offset: read(input)? }),
        };
        Some(Self { epoch, time, own: Some(Own { number, done, jumps, place, rotation, ride }) })
    }
}

/// How many bytes a field takes, besides its value.
pub(super) const FIELD_HEADER: usize = 5;

impl Record {
    /// Writes the beginning. Fields follow, and a zero at the end.
    pub fn begin(number: u32, birth: Option<&(String, String)>, out: &mut Writer) {
        out.count(u64::from(number) << 1 | u64::from(birth.is_some()));
        if let Some((class, name)) = birth {
            out.text(class);
            out.text(name);
        }
    }

    pub fn field(index: usize, is_place: bool, is_moving: bool, bytes: &[u8], out: &mut Writer) {
        out.count((index as u64 + 1) << 2 | u64::from(is_place) << 1 | u64::from(is_moving));
        out.block(bytes);
    }

    pub fn unpack(input: &mut Reader) -> Option<Self> {
        let head = input.count()?;
        let birth = if head & 1 == 1 { Some((read_text(input)?, read_text(input)?)) } else { None };
        let mut fields = Vec::new();
        loop {
            let head = input.count()?;
            if head == 0 {
                break;
            }
            let index = usize::try_from(head >> 2).ok()?.checked_sub(1)?;
            let (is_place, is_moving) = (head & 2 > 0, head & 1 > 0);
            fields.push(NewField { index, is_place, is_moving, bytes: input.block()?.to_vec() });
        }
        Some(Self { number: (head >> 1).try_into().ok()?, birth, fields })
    }
}

/// What a player does in one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Command {
    pub number: u32,
    /// How long the frame takes, in units of 2 µs.
    time: u16,
    /// Pitch and yaw before the frame, in steps.
    view: [i32; 2],
    /// What each action does, in steps, or nothing.
    actions: Vec<Option<[i32; 2]>>,
}

const TIME_STEPS: f32 = 500_000.0;
const VIEW_STEPS: f32 = (1 << 20) as f32 / 360.0;
const ACTION_STEPS: f32 = 4096.0;

const SAME_TIME: u8 = 1;
const SAME_VIEW: u8 = 2;
const SAME_ACTIONS: u8 = 4;

impl Command {
    /// Rounds what a player does, so that it is exactly the same at the host.
    pub fn new(number: u32, dt: f32, view: Rotator, actions: impl Iterator<Item = ActionState>) -> Self {
        let steps = |degrees: f32| (degrees * VIEW_STEPS).round() as i32;
        let action = |action: ActionState| {
            let value = (action.value * ACTION_STEPS).round();
            (action.active || value != Vec2::ZERO).then_some([value.x as i32, value.y as i32])
        };
        Self {
            number,
            time: (dt * TIME_STEPS).round() as u16,
            view: [steps(view.pitch), steps(view.yaw)],
            actions: actions.map(action).collect(),
        }
    }

    /// One of which only the number matters.
    pub fn numbered(number: u32) -> Self {
        Self { number, ..Self::default() }
    }

    pub fn dt(&self) -> f32 {
        f32::from(self.time) / TIME_STEPS
    }

    pub fn view(&self) -> Rotator {
        Rotator::new(self.view[0] as f32 / VIEW_STEPS, self.view[1] as f32 / VIEW_STEPS, 0.0)
    }

    /// What the actions do now, given what they did before.
    pub fn actions<'a>(&'a self, before: impl Iterator<Item = ActionState> + 'a) -> impl Iterator<Item = ActionState> {
        self.actions.iter().zip(before).map(|(action, before)| ActionState {
            value: action.map_or(Vec2::ZERO, |[x, y]| Vec2::new(x as f32, y as f32) / ACTION_STEPS),
            active: action.is_some(),
            started: action.is_some() && !before.active,
            completed: action.is_none() && before.active,
        })
    }

    /// Writes it down as what is different from the one before.
    pub fn pack(&self, before: &Self, out: &mut Writer) {
        let mut same = if self.time == before.time { SAME_TIME } else { 0 };
        same |= if self.view == before.view { SAME_VIEW } else { 0 };
        same |= if self.actions == before.actions { SAME_ACTIONS } else { 0 };
        out.u8(same);
        if same & SAME_TIME == 0 {
            out.u16(self.time);
        }
        if same & SAME_VIEW == 0 {
            for (now, before) in self.view.iter().zip(before.view) {
                out.signed(i64::from(*now) - i64::from(before));
            }
        }
        if same & SAME_ACTIONS == 0 {
            out.count(self.actions.len() as u64);
            for bits in self.actions.chunks(8) {
                out.u8(bits.iter().enumerate().fold(0, |all, (bit, action)| all | u8::from(action.is_some()) << bit));
            }
            self.actions.iter().flatten().flatten().for_each(|number| out.signed(i64::from(*number)));
        }
    }

    pub fn unpack(number: u32, before: &Self, input: &mut Reader) -> Option<Self> {
        let same = input.u8()?;
        let mut command = Self { number, ..before.clone() };
        if same & SAME_TIME == 0 {
            command.time = input.u16()?;
        }
        if same & SAME_VIEW == 0 {
            for number in &mut command.view {
                *number = number.checked_add(input.signed()?.try_into().ok()?)?;
            }
        }
        if same & SAME_ACTIONS == 0 {
            let length = input.size().filter(|length| *length <= 256)?;
            let bits = input.raw(length.div_ceil(8))?;
            command.actions.clear();
            for index in 0..length {
                let is_active = bits[index / 8] >> (index % 8) & 1 == 1;
                let mut number = || input.signed()?.try_into().ok();
                command.actions.push(if is_active { Some([number()?, number()?]) } else { None });
            }
        }
        Some(command)
    }
}

/// Everything a guest sends in one payload: the commands that the host may not
/// have got yet, the oldest first.
pub(super) fn pack_commands<'a>(epoch: u8, commands: impl Iterator<Item = &'a Command>) -> Vec<u8> {
    let commands: Vec<_> = commands.collect();
    let mut out = Writer::default();
    out.u8(epoch);
    out.count(commands.first().map_or(0, |command| command.number.into()));
    let mut before = &Command::default();
    for command in commands {
        command.pack(before, &mut out);
        before = command;
    }
    out.bytes
}

pub(super) fn unpack_commands(bytes: &[u8]) -> Option<(u8, Vec<Command>)> {
    let input = &mut Reader::new(bytes);
    let (epoch, mut number) = (input.u8()?, read_number(input)?);
    let mut commands: Vec<Command> = Vec::new();
    while !input.is_empty() {
        let command = Command::unpack(number, commands.last().unwrap_or(&Command::default()), input)?;
        commands.push(command);
        number = number.checked_add(1)?;
    }
    Some((epoch, commands))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_back_as_they_were_said() {
        let transform = Transform::at(Vec3::new(1.0, 2.0, 3.0));
        let venue = Venue { name: "levels/a.ron".into(), text: Some("()".into()), fingerprint: u64::MAX };
        let sound = |name: &str, source: Source, volume: f32| {
            FromHost::Moment(1, Moment::Sound { name: name.to_owned(), source, volume, pitch: 1.0 })
        };
        for message in [
            FromHost::Level { epoch: 3, player: 2, venue },
            FromHost::Gone(77, vec![1, 300, 70_000]),
            sound("click", Source::Everywhere, 0.0),
            sound("hit", Source::At(Vec3::ONE, "stone".into()), -6.0),
            sound("hum", Source::On(9, 2), 0.0),
            FromHost::Moment(1, Moment::Effect("smoke".into(), transform)),
            FromHost::Values([("coins".to_owned(), Datum::Number(3.0))].into(), vec!["old".into()]),
            FromHost::Shown("ui/shop.ron".into(), true),
            FromHost::Players(vec![PlayerCard { id: 1, name: "Bình".into(), pawn: 12 }]),
            FromHost::Music(Music::default()),
            FromHost::View(Rotator::new(1.0, 2.0, 0.0)),
            FromHost::Field(5, 6, 7, vec![1, 2, 3]),
        ] {
            let bytes = message.pack();
            assert_eq!(FromHost::unpack(&bytes).as_ref(), Some(&message));
            for length in 0..bytes.len() {
                let _ = FromHost::unpack(&bytes[..length]);
            }
        }
        for message in [
            FromGuest::Ready(9),
            FromGuest::Called("buy".into()),
            FromGuest::Typed("name".into(), Datum::Text("An".into())),
            FromGuest::Closed("ui/shop.ron".into()),
        ] {
            assert_eq!(FromGuest::unpack(&message.pack()).as_ref(), Some(&message));
        }
    }

    #[test]
    fn commands_are_short_and_come_back_exactly() {
        let on = |x: f32, y: f32| ActionState { value: Vec2::new(x, y), active: true, ..ActionState::default() };
        let off = ActionState::default();
        let mut commands = Vec::new();
        for number in 0..20 {
            let view = Rotator::new(-10.0 + number as f32 * 0.01, 170.0 + number as f32, 0.0);
            let actions = [on(0.0, 1.0), off, on(0.07 * number as f32, -0.01), off, off, off, off, off, on(1.0, 0.0)];
            commands.push(Command::new(100 + number, 1.0 / 60.0, view, actions.into_iter()));
        }
        let bytes = pack_commands(4, commands.iter());
        assert!(bytes.len() < 20 * 17, "{} bytes", bytes.len());
        assert_eq!(unpack_commands(&bytes), Some((4, commands.clone())));

        let still = vec![commands[0].clone(); 20];
        let length = pack_commands(4, still.iter()).len();
        assert!(length < 50, "{length} bytes");
        let actions: Vec<_> = commands[0].actions([off; 9].into_iter()).collect();
        assert!(actions[0].started && !actions[1].started && actions[8].value == Vec2::X);
        assert!(commands[1].actions(actions.into_iter()).all(|action| !action.started));
    }
}
