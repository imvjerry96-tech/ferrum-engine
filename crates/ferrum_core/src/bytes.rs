/// What a handle is about. Its number only means something in the world that it
/// comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Actor,
    Part,
    Timer,
}

/// Writes values one after another, small numbers in few bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Writer {
    pub bytes: Vec<u8>,
    /// Where handles were written, for whoever puts something in their place
    /// that others understand. `None` if nobody does.
    pub links: Option<Vec<(usize, Link)>>,
}

/// Reads them again. Whatever comes from another computer may be cut short or
/// complete nonsense, so every function can answer `None`.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    pub rest: &'a [u8],
    guide: Option<&'a Guide<'a>>,
}

/// Says which handle is meant by what was put in its place.
pub type Guide<'a> = dyn Fn(Link, u64) -> u64 + 'a;

macro_rules! numbers {
    ($($name:ident),*) => {
        impl Writer {
            $(pub fn $name(&mut self, value: $name) {
                self.bytes.extend(value.to_le_bytes());
            })*
        }

        impl Reader<'_> {
            $(pub fn $name(&mut self) -> Option<$name> {
                let (bytes, rest) = self.rest.split_first_chunk()?;
                self.rest = rest;
                Some($name::from_le_bytes(*bytes))
            })*
        }
    };
}

numbers!(u8, u16, u32, u64, i16, f32, f64);

impl Writer {
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// One byte for numbers up to 127, two up to 16383 and so on.
    pub fn count(&mut self, mut value: u64) {
        while value > 0x7F {
            self.bytes.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.bytes.push(value as u8);
    }

    /// The same for numbers that may be negative: one byte from -64 to 63.
    pub fn signed(&mut self, value: i64) {
        self.count((value << 1 ^ value >> 63) as u64);
    }

    pub fn flag(&mut self, value: bool) {
        self.bytes.push(value.into());
    }

    /// Eight bytes for a handle, but only if it can be understood elsewhere.
    /// Says whether.
    pub fn link(&mut self, link: Link, bits: u64) -> bool {
        let Some(links) = &mut self.links else { return false };
        links.push((self.bytes.len(), link));
        self.u64(bits);
        true
    }

    /// Puts something else in the place of all handles.
    pub fn replace_links(&mut self, mut stands_for: impl FnMut(Link, u64) -> u64) {
        for (place, link) in self.links.iter_mut().flat_map(std::mem::take) {
            let bytes = self.bytes[place..].first_chunk_mut().expect("a handle was written here");
            *bytes = stands_for(link, u64::from_le_bytes(*bytes)).to_le_bytes();
        }
    }

    /// Bytes without their number.
    pub fn raw(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// Their number, then the bytes.
    pub fn block(&mut self, bytes: &[u8]) {
        self.count(bytes.len() as u64);
        self.raw(bytes);
    }

    /// Bytes that somebody else has written, and how many. The handles in them
    /// count as written here.
    pub fn enclose(&mut self, other: &Self) {
        self.count(other.bytes.len() as u64);
        if let (Some(links), Some(others)) = (&mut self.links, &other.links) {
            links.extend(others.iter().map(|(place, link)| (place + self.bytes.len(), *link)));
        }
        self.raw(&other.bytes);
    }

    pub fn text(&mut self, text: &str) {
        self.block(text.as_bytes());
    }
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes, guide: None }
    }

    /// The same for bytes with handles in them.
    pub fn with_guide(bytes: &'a [u8], guide: &'a Guide<'a>) -> Self {
        Self { rest: bytes, guide: Some(guide) }
    }

    /// A handle, which is null if nobody knows what it stands for.
    pub fn link(&mut self, link: Link) -> Option<u64> {
        let number = self.u64()?;
        Some(self.guide.map_or(0, |guide| guide(link, number)))
    }

    pub fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    pub fn count(&mut self) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.u8()?;
            value |= u64::from(byte & 0x7F) << shift;
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    }

    /// A number that is used as an index or a length.
    pub fn size(&mut self) -> Option<usize> {
        self.count()?.try_into().ok()
    }

    pub fn signed(&mut self) -> Option<i64> {
        let value = self.count()?;
        Some((value >> 1) as i64 ^ -((value & 1) as i64))
    }

    pub fn flag(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    pub fn raw(&mut self, length: usize) -> Option<&'a [u8]> {
        let (bytes, rest) = self.rest.split_at_checked(length)?;
        self.rest = rest;
        Some(bytes)
    }

    pub fn block(&mut self) -> Option<&'a [u8]> {
        let length = self.size()?;
        self.raw(length)
    }

    pub fn text(&mut self) -> Option<&'a str> {
        str::from_utf8(self.block()?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_come_back_as_they_were_written() {
        let mut out = Writer::default();
        out.u16(513);
        out.f32(-1.5);
        out.f64(1e300);
        out.flag(true);
        out.text("đèn lồng");
        for value in [0, 1, 127, 128, 16383, 16384, u64::MAX] {
            out.count(value);
        }
        for value in [0, -1, 63, -64, 64, i64::MIN, i64::MAX] {
            out.signed(value);
        }
        let mut input = Reader::new(&out.bytes);
        assert_eq!((input.u16(), input.f32(), input.f64()), (Some(513), Some(-1.5), Some(1e300)));
        assert_eq!((input.flag(), input.text()), (Some(true), Some("đèn lồng")));
        for value in [0, 1, 127, 128, 16383, 16384, u64::MAX] {
            assert_eq!(input.count(), Some(value));
        }
        for value in [0, -1, 63, -64, 64, i64::MIN, i64::MAX] {
            assert_eq!(input.signed(), Some(value));
        }
        assert!(input.is_empty());
        assert_eq!(input.u8(), None, "nothing is left");
    }

    #[test]
    fn handles_are_translated_on_the_way() {
        let mut out = Writer::default();
        assert!(!out.link(Link::Actor, 5), "nobody would understand it");
        assert!(out.is_empty());
        out.links = Some(Vec::new());
        out.u8(1);
        assert!(out.link(Link::Actor, 5) && out.link(Link::Timer, 7));
        out.replace_links(|link, bits| if link == Link::Actor { bits * 100 } else { bits });
        let guide = |link, number| if link == Link::Actor { number / 100 + 1 } else { number };
        let mut input = Reader::with_guide(&out.bytes, &guide);
        assert_eq!((input.u8(), input.link(Link::Actor), input.link(Link::Timer)), (Some(1), Some(6), Some(7)));
        assert_eq!(Reader::new(&out.bytes[1..]).link(Link::Actor), Some(0));
        let mut around = Writer { links: Some(Vec::new()), ..Writer::default() };
        let mut inner = around.clone();
        inner.link(Link::Part, 3);
        around.text("x");
        around.enclose(&inner);
        around.replace_links(|_, bits| bits + 1);
        let mut input = Reader::with_guide(&around.bytes, &|_, number| number);
        assert_eq!(input.text(), Some("x"));
        assert_eq!(Reader::with_guide(input.block().unwrap(), &|_, number| number).link(Link::Part), Some(4));
    }

    #[test]
    fn small_numbers_take_little_room() {
        let length = |write: fn(&mut Writer)| {
            let mut out = Writer::default();
            write(&mut out);
            out.len()
        };
        assert_eq!([length(|x| x.count(127)), length(|x| x.count(128)), length(|x| x.count(16384))], [1, 2, 3]);
        assert_eq!([length(|x| x.signed(-64)), length(|x| x.signed(64)), length(|x| x.signed(-8192))], [1, 2, 2]);
    }

    #[test]
    fn nonsense_is_not_read_beyond_its_end() {
        assert_eq!(Reader::new(&[200]).count(), None);
        assert_eq!(Reader::new(&[255; 20]).count(), None, "no number is that long");
        assert_eq!(Reader::new(&[5, b'a', b'b']).text(), None);
        assert_eq!(Reader::new(&[2, 0xC3, 0x28]).text(), None, "that is not a text");
        assert_eq!(Reader::new(&[7]).flag(), None);
        let huge = [255, 255, 255, 255, 255, 255, 255, 255, 255, 1, 7];
        assert_eq!(Reader::new(&huge).block(), None);
    }
}
