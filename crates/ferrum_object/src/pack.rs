use std::collections::BTreeMap;

use ferrum_core::{LinearColor, Link, Name, Quat, Reader, Rotator, Vec3, Writer};

use crate::{Handle, Value};

/// Types whose values other computers and saved games can be told about, in few
/// bytes.
pub trait Pack {
    fn pack(&self, out: &mut Writer);

    /// Takes a value over. `None` if the bytes make no sense.
    fn unpack(&mut self, input: &mut Reader) -> Option<()>;

    /// Whether two packed values are as good as the same. Not every computer
    /// rounds in the same way.
    fn is_near(a: &[u8], b: &[u8]) -> bool {
        a == b
    }
}

/// Differences between two numbers that nobody notices.
const NEAR: f32 = 1e-3;

fn are_near<const N: usize>(a: &[u8], b: &[u8]) -> bool {
    let read = |bytes| {
        let mut input = Reader::new(bytes);
        let mut numbers = [0.0; N];
        numbers.iter_mut().try_for_each(|number| {
            *number = input.f32()?;
            Some(())
        })?;
        Some(numbers)
    };
    let (Some(a), Some(b)) = (read(a), read(b)) else { return a == b };
    a.iter().zip(&b).all(|(a, b)| a == b || (a - b).abs() <= NEAR * a.abs().max(b.abs()).max(1.0))
}

impl Pack for bool {
    fn pack(&self, out: &mut Writer) {
        out.flag(*self);
    }
    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        *self = input.flag()?;
        Some(())
    }
}

impl Pack for i32 {
    fn pack(&self, out: &mut Writer) {
        out.signed(i64::from(*self));
    }
    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        *self = input.signed()?.try_into().ok()?;
        Some(())
    }
}

impl Pack for u32 {
    fn pack(&self, out: &mut Writer) {
        out.count(u64::from(*self));
    }
    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        *self = input.count()?.try_into().ok()?;
        Some(())
    }
}

impl Pack for usize {
    fn pack(&self, out: &mut Writer) {
        out.count(*self as u64);
    }
    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        *self = input.size()?;
        Some(())
    }
}

impl Pack for f32 {
    fn pack(&self, out: &mut Writer) {
        out.f32(*self);
    }
    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        *self = input.f32()?;
        Some(())
    }
    fn is_near(a: &[u8], b: &[u8]) -> bool {
        are_near::<1>(a, b)
    }
}

impl Pack for String {
    fn pack(&self, out: &mut Writer) {
        out.text(self);
    }
    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        input.text()?.clone_into(self);
        Some(())
    }
}

impl Pack for Name {
    fn pack(&self, out: &mut Writer) {
        out.text(self.as_str());
    }
    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        *self = Name::new(input.text()?);
        Some(())
    }
}

macro_rules! pack_triple {
    ($($ty:ident { $x:ident, $y:ident, $z:ident }),*) => {$(
        impl Pack for $ty {
            fn pack(&self, out: &mut Writer) {
                [self.$x, self.$y, self.$z].iter().for_each(|number| out.f32(*number));
            }
            fn unpack(&mut self, input: &mut Reader) -> Option<()> {
                *self = $ty { $x: input.f32()?, $y: input.f32()?, $z: input.f32()? };
                Some(())
            }
            fn is_near(a: &[u8], b: &[u8]) -> bool {
                are_near::<3>(a, b)
            }
        }
    )*};
}

pack_triple!(Vec3 { x, y, z }, LinearColor { r, g, b }, Rotator { pitch, yaw, roll });

/// The steps between -1/√2 and 1/√2 that a part of a rotation can have.
const TURN_STEPS: f32 = 16383.0 * std::f32::consts::SQRT_2;

/// Six bytes: the largest of the four numbers follows from the others.
impl Pack for Quat {
    fn pack(&self, out: &mut Writer) {
        let all = self.normalize().to_array();
        let largest = (0..4).max_by(|a, b| all[*a].abs().total_cmp(&all[*b].abs())).expect("there are four");
        // A rotation and its opposite are the same.
        let sign = all[largest].signum();
        let mut bits = largest as u64;
        for (_, number) in all.iter().enumerate().filter(|(index, _)| *index != largest) {
            let steps = (number * sign * TURN_STEPS).round() as i64 + 16383;
            bits = bits << 15 | steps.clamp(0, 32767) as u64;
        }
        out.raw(&bits.to_le_bytes()[..6]);
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        let mut bytes = [0; 8];
        bytes[..6].copy_from_slice(input.raw(6)?);
        let mut bits = u64::from_le_bytes(bytes);
        let mut small = [0.0; 3];
        for number in small.iter_mut().rev() {
            *number = ((bits & 32767) as i64 - 16383) as f32 / TURN_STEPS;
            bits >>= 15;
        }
        let largest = (bits & 3) as usize;
        let rest = 1.0 - small.iter().map(|number| number * number).sum::<f32>();
        let mut all = [0.0; 4];
        all[largest] = rest.max(0.0).sqrt();
        let others = (0..4).filter(|index| *index != largest);
        others.zip(small).for_each(|(index, number)| all[index] = number);
        *self = Quat::from_array(all).normalize();
        Some(())
    }

    fn is_near(a: &[u8], b: &[u8]) -> bool {
        let read = |bytes| {
            let mut turn = Quat::IDENTITY;
            turn.unpack(&mut Reader::new(bytes)).map(|()| turn)
        };
        match (read(a), read(b)) {
            (Some(a), Some(b)) => a.angle_between(b) < 0.01,
            _ => a == b,
        }
    }
}

macro_rules! pack_as {
    ($($ty:ty as $name:ident),*) => {$(
        impl Pack for $ty {
            fn pack(&self, out: &mut Writer) {
                out.$name(*self);
            }
            fn unpack(&mut self, input: &mut Reader) -> Option<()> {
                *self = input.$name()?;
                Some(())
            }
        }
    )*};
}

pack_as!(f64 as f64, u64 as count, i64 as signed);

macro_rules! pack_tuple {
    ($($ty:ident $index:tt),*) => {
        impl<$($ty: Pack),*> Pack for ($($ty,)*) {
            fn pack(&self, out: &mut Writer) {
                $(self.$index.pack(out);)*
            }
            fn unpack(&mut self, input: &mut Reader) -> Option<()> {
                $(self.$index.unpack(input)?;)*
                Some(())
            }
        }
    };
}

pack_tuple!(A 0, B 1);
pack_tuple!(A 0, B 1, C 2);
pack_tuple!(A 0, B 1, C 2, D 3);

impl<T: Pack + Default> Pack for Option<T> {
    fn pack(&self, out: &mut Writer) {
        out.flag(self.is_some());
        self.iter().for_each(|value| value.pack(out));
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        *self = None;
        if input.flag()? {
            self.insert(T::default()).unpack(input)?;
        }
        Some(())
    }
}

impl<T: Pack + Default> Pack for Vec<T> {
    fn pack(&self, out: &mut Writer) {
        out.count(self.len() as u64);
        self.iter().for_each(|value| value.pack(out));
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        self.clear();
        for _ in 0..input.size()? {
            let mut value = T::default();
            value.unpack(input)?;
            self.push(value);
        }
        Some(())
    }
}

/// What handles can point to whose meaning is known elsewhere, too.
pub trait Linked {
    const LINK: Link;
}

/// Where nobody can translate them, handles stay as they are.
impl<T: Linked> Pack for Handle<T> {
    fn pack(&self, out: &mut Writer) {
        let place = out.len();
        out.flag(true);
        if !out.link(T::LINK, self.to_bits()) {
            out.bytes[place] = 0;
        }
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        if input.flag()? {
            *self = Self::from_bits(input.link(T::LINK)?);
        }
        Some(())
    }
}

impl Pack for Value {
    fn pack(&self, out: &mut Writer) {
        match self {
            Self::Bool(value) => out.u8((*value).into()),
            Self::Int(value) => {
                out.u8(2);
                out.signed(*value);
            }
            Self::Float(value) => {
                out.u8(3);
                out.f64(*value);
            }
            Self::Text(value) => {
                out.u8(4);
                out.text(value);
            }
            Self::Vector(value) => {
                out.u8(5);
                value.pack(out);
            }
        }
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        *self = match input.u8()? {
            0 => Self::Bool(false),
            1 => Self::Bool(true),
            2 => Self::Int(input.signed()?),
            3 => Self::Float(input.f64()?),
            4 => Self::Text(input.text()?.to_owned()),
            5 => Self::Vector(Vec3::new(input.f32()?, input.f32()?, input.f32()?)),
            _ => return None,
        };
        Some(())
    }
}

impl<T: Pack + Default> Pack for BTreeMap<String, T> {
    fn pack(&self, out: &mut Writer) {
        out.count(self.len() as u64);
        for (name, value) in self {
            out.text(name);
            value.pack(out);
        }
    }

    fn unpack(&mut self, input: &mut Reader) -> Option<()> {
        self.clear();
        for _ in 0..input.size()? {
            let name = input.text()?.to_owned();
            let mut value = T::default();
            value.unpack(input)?;
            self.insert(name, value);
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back<T: Pack>(value: &T, mut other: T) -> (T, usize) {
        let mut out = Writer::default();
        value.pack(&mut out);
        let mut input = Reader::new(&out.bytes);
        other.unpack(&mut input).expect("it makes sense");
        assert!(input.is_empty());
        (other, out.len())
    }

    #[test]
    fn rotations_take_six_bytes_and_stay_exact() {
        for index in 0..1000 {
            let index = index as f32;
            let turn = Rotator::new((index * 7.3).sin() * 89.0, index * 31.7, (index * 3.1).sin() * 180.0).to_quat();
            let (back, length) = there_and_back(&turn, Quat::IDENTITY);
            assert_eq!(length, 6);
            // The angle between two rotations is not exact enough to look at.
            let error = Vec3::AXES.map(|axis| (turn * axis).distance(back * axis)).into_iter().fold(0.0, f32::max);
            assert!(error < 2e-4, "{turn} became {back}");
        }
        assert_eq!(there_and_back(&Quat::IDENTITY, Quat::from_rotation_x(1.0)).0, Quat::IDENTITY);
    }

    #[test]
    fn lists_take_the_place_of_what_was_there() {
        let list = |pairs: &[(&str, f32)]| pairs.iter().map(|(name, value)| ((*name).to_owned(), *value)).collect();
        let (new, old): (BTreeMap<String, f32>, _) = (list(&[("speed", 3.5), ("falling", 1.0)]), list(&[("old", 1.0)]));
        assert_eq!(there_and_back(&new, old).0, new);
        assert_eq!(BTreeMap::<String, f32>::new().unpack(&mut Reader::new(&[9, 1])), None);
        let row = vec![Some((1_u32, 2.5_f64, "x".to_owned())), None];
        assert_eq!(there_and_back(&row, vec![None; 7]).0, row);
        assert_eq!(Vec::<u32>::new().unpack(&mut Reader::new(&[255, 255, 255, 255, 255, 1])), None);
    }

    #[test]
    fn values_of_every_kind_come_back() {
        let text = Value::Text("đèn".to_owned());
        let all = vec![Value::Bool(true), Value::Int(-7), Value::Float(0.1), text, Value::Vector(Vec3::X)];
        assert_eq!(there_and_back(&all, Vec::new()).0, all);
    }

    struct Lamp;
    impl Linked for Lamp {
        const LINK: Link = Link::Actor;
    }

    #[test]
    fn handles_only_travel_if_somebody_can_translate_them() {
        let (here, there) = (Handle::<Lamp>::from_bits(1 << 32 | 3), Handle::<Lamp>::from_bits(1 << 32 | 9));
        assert_eq!(there_and_back(&here, there), (there, 1), "it stays as it was");
        let mut out = Writer { links: Some(Vec::new()), ..Writer::default() };
        here.pack(&mut out);
        out.replace_links(|_, bits| if bits == here.to_bits() { 42 } else { 0 });
        let guide = |_, number| if number == 42 { there.to_bits() } else { 0 };
        let mut back = Handle::<Lamp>::default();
        back.unpack(&mut Reader::with_guide(&out.bytes, &guide)).unwrap();
        assert_eq!(back, there);
    }
}
