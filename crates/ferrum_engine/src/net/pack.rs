//! What there is to tell about an actor, and how it is written down.

use std::f32::consts::TAU;

use ferrum_core::{Quat, Reader, Transform, Vec3, Writer};
use ferrum_object::Pack;
use ferrum_physics::BodyKind;

use crate::{
    ActorId, ComponentId, World,
    components::{CharacterMovement, Label, PointLightComponent, Speaker, SpotLightComponent},
    world::is_about_body,
};

/// One thing that others have to know about an actor. Parts go by their number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    /// A field of the actor itself.
    Own(usize),
    /// What a part is that was added later on, in the order of their numbers.
    Part(usize),
    /// Where a part is, seen from the one that it is attached to.
    Place(usize),
    /// A field of a part.
    Of(usize, usize),
}

/// All spots of an actor in one row. It only ever grows at its end, so a spot
/// has the same number on every computer.
#[derive(Clone, Debug, Default)]
pub(super) struct Layout {
    pub spots: Vec<Spot>,
    parts: usize,
    /// Set once the fields of the actor itself are in.
    is_begun: bool,
}

/// Steps per cm that places are rounded to.
const STEPS: f64 = 32.0;

/// Where something is, in as few bytes as possible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub transform: Transform,
    /// How often it was moved without travelling. Between two places with
    /// different numbers there is no way.
    pub jumps: u8,
}

const YAW: u8 = 1;
const TURNED: u8 = 2;
const SCALED: u8 = 4;
const JUMPED: u8 = 8;

impl Place {
    pub fn pack(&self, out: &mut Writer) {
        let Transform { translation, rotation, scale } = self.transform;
        let is_upright = rotation.x.abs() < 1e-4 && rotation.y.abs() < 1e-4;
        let is_turned = rotation.w.abs() < 1.0 - 1e-7;
        let mut kind = match (is_turned, is_upright) {
            (false, _) => 0,
            (true, true) => YAW,
            (true, false) => TURNED,
        };
        let turn = kind;
        kind |= if scale.distance(Vec3::ONE) > 1e-4 { SCALED } else { 0 };
        kind |= if self.jumps > 0 { JUMPED } else { 0 };
        out.u8(kind);
        translation.to_array().iter().for_each(|x| out.signed((f64::from(*x) * STEPS).round() as i64));
        match turn {
            YAW => out.u16((2.0 * rotation.z.atan2(rotation.w) / TAU * 65536.0).round() as i64 as u16),
            TURNED => rotation.pack(out),
            _ => {}
        }
        if kind & SCALED > 0 {
            scale.pack(out);
        }
        if kind & JUMPED > 0 {
            out.u8(self.jumps);
        }
    }

    pub fn unpack(input: &mut Reader) -> Option<Self> {
        let kind = input.u8()?;
        let mut number = || Some((input.signed()? as f64 / STEPS) as f32);
        let mut transform = Transform::at(Vec3::new(number()?, number()?, number()?));
        match kind & (YAW | TURNED) {
            0 => {}
            YAW => transform.rotation = Quat::from_rotation_z(f32::from(input.u16()?) / 65536.0 * TAU),
            TURNED => transform.rotation.unpack(input)?,
            _ => return None,
        }
        if kind & SCALED > 0 {
            transform.scale.unpack(input)?;
        }
        let jumps = if kind & JUMPED > 0 { input.u8()? } else { 0 };
        Some(Self { transform, jumps })
    }

    /// Part of the way to another place.
    pub fn towards(&self, other: &Self, share: f32) -> Transform {
        let (a, b) = (&self.transform, &other.transform);
        Transform {
            translation: a.translation.lerp(b.translation, share),
            rotation: a.rotation.slerp(b.rotation, share),
            scale: a.scale.lerp(b.scale, share),
        }
    }

    pub fn is_near(a: &[u8], b: &[u8]) -> bool {
        match (Self::unpack(&mut Reader::new(a)), Self::unpack(&mut Reader::new(b))) {
            (Some(a), Some(b)) => {
                let (a, b) = (a.transform, b.transform);
                a.translation.distance(b.translation) < 0.5
                    && a.rotation.angle_between(b.rotation) < 0.02
                    && a.scale.distance(b.scale) < 0.01
            }
            _ => false,
        }
    }
}

/// Something that carries a character along: the number of the actor, which of
/// its parts, and where the character stands, seen from there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ride {
    pub number: u32,
    pub part: usize,
    pub offset: Vec3,
}

impl World {
    /// Adds what an actor has got since the last time.
    pub(super) fn lay_out(&self, id: ActorId, layout: &mut Layout) {
        let Some(record) = self.actors.get(id) else { return };
        if !layout.is_begun {
            layout.is_begun = true;
            layout.spots.extend(record.class.travelling().map(|(field, _)| Spot::Own(field)));
        }
        for (part, component) in record.components.iter().enumerate().skip(layout.parts) {
            let Some(object) = self.components.get(*component).and_then(|part| part.object.as_ref()) else { return };
            if part >= record.share.parts {
                layout.spots.push(Spot::Part(part));
            }
            layout.spots.push(Spot::Place(part));
            layout.spots.extend(object.class().travelling().map(|(field, _)| Spot::Of(part, field)));
            layout.parts = part + 1;
        }
    }

    fn nth_part(&self, id: ActorId, part: usize) -> Option<ComponentId> {
        self.components_of(id).get(part).copied()
    }

    /// The number of a part, seen from its actor.
    pub(crate) fn part_number(&self, component: ComponentId) -> Option<(ActorId, usize)> {
        let owner = self.component_owner(component)?;
        Some((owner, self.components_of(owner).iter().position(|id| *id == component)?))
    }

    /// Whether a part only changes what is seen and heard, and not what happens.
    pub(super) fn is_show_part(&self, id: ActorId, part: usize) -> bool {
        let object = self.nth_part(id, part).and_then(|part| self.components.get(part)?.object.as_ref());
        object.is_some_and(|object| {
            let any = object.as_any();
            let is_light = any.is::<PointLightComponent>() || any.is::<SpotLightComponent>();
            is_light || any.is::<Speaker>() || any.is::<Label>() || object.is_show()
        })
    }

    pub(super) fn place_of(&self, id: ActorId, part: usize) -> Option<Place> {
        let record = self.actors.get(id)?;
        let jumps = if part == 0 { record.share.jumps } else { 0 };
        Some(Place { transform: self.relative_transform(self.nth_part(id, part)?), jumps })
    }

    /// Writes down what a spot is like. False if there is no such thing.
    pub(crate) fn pack_spot(&self, id: ActorId, spot: Spot, out: &mut Writer) -> bool {
        let mut pack = || {
            match spot {
                Spot::Own(field) => {
                    let actor = self.actors.get(id)?.behavior.as_ref()?;
                    let field = actor.class().fields.get(field)?;
                    (field.pack)(actor.as_any(), field.name, out);
                }
                Spot::Part(part) => {
                    let record = self.components.get(self.nth_part(id, part)?)?;
                    out.text(record.object.as_ref()?.class().name);
                    out.text(&record.name);
                    out.count(self.part_number(record.parent)?.1 as u64);
                }
                Spot::Place(part) => self.place_of(id, part)?.pack(out),
                Spot::Of(part, field) => {
                    let part = self.components.get(self.nth_part(id, part)?)?.object.as_ref()?;
                    let field = part.class().fields.get(field)?;
                    (field.pack)(part.as_any(), field.name, out);
                }
            }
            Some(())
        };
        pack().is_some()
    }

    /// Makes a spot what the bytes say. False if they make no sense.
    pub(super) fn unpack_spot(&mut self, id: ActorId, spot: Spot, bytes: &[u8]) -> bool {
        let mut now = Writer::default();
        if self.pack_spot(id, spot, &mut now) && now.bytes == bytes {
            return true;
        }
        self.unpack(id, spot, &mut Reader::new(bytes)).is_some()
    }

    pub(crate) fn unpack(&mut self, id: ActorId, spot: Spot, input: &mut Reader) -> Option<()> {
        match spot {
            Spot::Own(field) => {
                let actor = self.actors.get_mut(id)?.behavior.as_mut()?;
                let field = actor.class().fields.get(field)?;
                (field.unpack)(actor.as_any_mut(), field.name, input).then_some(())
            }
            Spot::Part(part) => {
                let (class, name, parent) = (input.text()?, input.text()?.to_owned(), input.size()?);
                if self.nth_part(id, part).is_none() {
                    let parent = self.nth_part(id, parent)?;
                    self.add_component_of(id, class, &name, Some(parent), Transform::IDENTITY, &[]).ok()?;
                }
                Some(())
            }
            Spot::Place(part) => {
                let place = Place::unpack(input)?;
                self.set_relative_transform(self.nth_part(id, part)?, place.transform);
                Some(())
            }
            Spot::Of(part, field) => {
                let part = self.nth_part(id, part)?;
                self.tell_of(part);
                let object = self.components.get_mut(part)?.object.as_mut()?;
                let class = object.class();
                let field = class.fields.get(field)?;
                let is_fine = (field.unpack)(object.as_any_mut(), field.name, input);
                if is_about_body(class, field.name) && self.actors.get(id).is_some_and(|record| record.is_built) {
                    self.rebuild_body(part);
                }
                is_fine.then_some(())
            }
        }
    }

    /// Whether two packed values of a spot are as good as the same.
    pub(super) fn is_near(&self, id: ActorId, spot: Spot, a: &[u8], b: &[u8]) -> bool {
        let field = || match spot {
            Spot::Own(field) => self.class_of(id)?.fields.get(field),
            Spot::Of(part, field) => self.component_class(self.nth_part(id, part)?)?.fields.get(field),
            Spot::Part(_) | Spot::Place(_) => None,
        };
        a == b
            || match spot {
                Spot::Place(_) => Place::is_near(a, b),
                _ => field().is_some_and(|field| (field.is_near)(a, b)),
            }
    }

    /// What carries a character along. This has to be asked right after the
    /// character has moved, before physics moves what is under it.
    pub(super) fn ride_of(&self, pawn: ActorId) -> Option<Ride> {
        let (body, owner) = self.component(self.find_component::<CharacterMovement>(pawn)?)?.carrier()?;
        let owner = ActorId::from_bits(owner);
        let number = self.actors.get(owner)?.share.number;
        let is_it = |id: &ComponentId| {
            let part = self.components.get(*id).and_then(|part| part.body);
            part.is_some_and(|(other, kind)| other == body && kind == BodyKind::Kinematic)
        };
        let part = self.components_of(owner).iter().position(is_it).filter(|_| number > 0)?;
        // Code may have moved the part already, but this is where one can stand on it.
        let (place, rotation) = self.physics.pose(body)?;
        let offset = rotation.inverse() * (self.actor_transform(pawn).translation - place);
        Some(Ride { number, part, offset })
    }

    /// Where somebody is who rides on a part like this.
    pub(super) fn place_on(&self, carrier: ActorId, ride: &Ride) -> Option<Vec3> {
        let base = self.component_transform(self.nth_part(carrier, ride.part)?);
        Some(base.translation + base.rotation * ride.offset)
    }

    /// Lets the parts of an actor do things that are done once, or not.
    pub(crate) fn hold(&mut self, id: ActorId, is_held: bool) {
        for part in self.components_of(id).to_vec() {
            if let Some(object) = self.components.get_mut(part).and_then(|part| part.object.as_mut()) {
                object.hold(is_held);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ferrum_core::Rotator;

    use super::*;

    fn there_and_back(transform: Transform, jumps: u8) -> (Place, usize) {
        let mut out = Writer::default();
        Place { transform, jumps }.pack(&mut out);
        let mut input = Reader::new(&out.bytes);
        let place = Place::unpack(&mut input).unwrap();
        assert!(input.is_empty());
        (place, out.len())
    }

    #[test]
    fn places_take_few_bytes() {
        let at = Vec3::new(-1700.25, 20_000.5, 100.0);
        for (rotation, scale, jumps, most) in [
            (Rotator::ZERO, Vec3::ONE, 0, 10),
            (Rotator::from_yaw(-170.0), Vec3::ONE, 0, 12),
            (Rotator::new(20.0, 30.0, -40.0), Vec3::ONE, 0, 16),
            (Rotator::from_yaw(90.0), Vec3::new(1.0, 2.0, 0.5), 7, 25),
        ] {
            let transform = Transform { scale, ..Transform::at(at).with_rotation(rotation) };
            let (place, length) = there_and_back(transform, jumps);
            assert!(length <= most, "{length} bytes");
            assert!(place.transform.translation.distance(at) < 0.03, "{place:?}");
            assert!(place.transform.rotation.angle_between(transform.rotation) < 1e-3, "{place:?}");
            assert_eq!((place.transform.scale, place.jumps), (scale, jumps));
        }
    }
}
