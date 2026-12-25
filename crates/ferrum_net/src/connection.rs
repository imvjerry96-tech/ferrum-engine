use std::{
    collections::{BTreeMap, VecDeque},
    net::SocketAddr,
};

use ferrum_core::{Reader, Writer};

use crate::{PATIENCE, kind};

/// Longest packet. Networks take longer ones apart, or drop them.
const MAX_PACKET: usize = 1200;
/// Kind, id, number, newest that came, which before it came, how long ago, and
/// how many pieces of messages follow.
const HEADER: usize = 1 + 8 + 4 + 4 + 4 + 1 + 1;
/// Offset and length of a piece.
const PIECE_HEADER: usize = 4 + 2;
/// Messages travel in pieces of at most so many bytes, to leave room for others.
const MAX_PIECE: usize = 480;
/// Of a message.
const MAX_MESSAGE: usize = 16 << 20;
/// How many bytes of messages may be on their way at the same time.
const WINDOW: u32 = 256 << 10;

/// Bytes that fit into one packet if no messages are waiting.
pub const MAX_PAYLOAD: usize = MAX_PACKET - HEADER;

/// Bytes per second. Connections begin in the middle and find out by themselves
/// how much gets through.
const SLOWEST: f64 = 16e3;
const FIRST: f64 = 150e3;
const FASTEST: f64 = 1e6;
/// What the network adds to each packet.
const ENVELOPE: usize = 28;

/// One of two sides that know each other.
///
/// Packets are taken in the order in which they were sent, or not at all: one
/// that was overtaken counts as lost. So the sender finds out for certain what
/// happened to each, soon after a later one was answered.
pub struct Connection {
    /// Known to both sides and to nobody who cannot read their packets.
    pub(crate) id: u64,
    pub(crate) address: SocketAddr,
    /// Number of the next packet.
    next: u32,
    /// The newest packet that came, and which of the 32 before it did.
    newest: u32,
    before: u32,
    newest_at: f64,
    /// Sent, and nothing is known about them yet.
    flying: VecDeque<Flight>,
    receipts: Vec<(u32, bool)>,
    payloads: VecDeque<Vec<u8>>,
    outbox: Outbox,
    inbox: Inbox,
    heard: f64,
    round_trip: f64,
    /// Seconds that the quickest answer took of late.
    quickest: f64,
    loss: f64,
    rate: f64,
    allowance: f64,
    refilled: f64,
    judged: f64,
    sent: u64,
    received: u64,
}

struct Flight {
    number: u32,
    sent: f64,
}

/// Messages on their way out, as one long row of bytes cut into pieces.
#[derive(Default)]
struct Outbox {
    end: u32,
    pieces: VecDeque<Piece>,
}

struct Piece {
    offset: u32,
    bytes: Vec<u8>,
    /// The packet that carries it right now.
    carrier: Option<u32>,
}

/// The same row of bytes on the other side.
#[derive(Default)]
struct Inbox {
    /// Everything before this has arrived.
    end: u32,
    early: BTreeMap<u32, Vec<u8>>,
    /// The beginning of a message whose end is missing.
    started: Vec<u8>,
    messages: VecDeque<Vec<u8>>,
}

impl Connection {
    pub(crate) fn new(id: u64, address: SocketAddr, now: f64) -> Self {
        Self {
            id,
            address,
            next: 1,
            newest: 0,
            before: 0,
            newest_at: now,
            flying: VecDeque::new(),
            receipts: Vec::new(),
            payloads: VecDeque::new(),
            outbox: Outbox::default(),
            inbox: Inbox::default(),
            heard: now,
            round_trip: 0.1,
            quickest: f64::INFINITY,
            loss: 0.0,
            rate: FIRST,
            allowance: FIRST * 0.1,
            refilled: now,
            judged: now,
            sent: 0,
            received: 0,
        }
    }

    // ---- For whoever uses it ----

    /// Sends a message that arrives for certain, after all before it.
    pub fn say(&mut self, message: &[u8]) {
        assert!(message.len() <= MAX_MESSAGE, "a message of {} bytes is too long", message.len());
        self.outbox.push(message);
    }

    /// The next message from the other side.
    pub fn hear(&mut self) -> Option<Vec<u8>> {
        self.inbox.messages.pop_front()
    }

    /// The next payload from the other side. Some may be missing before it.
    pub fn payload(&mut self) -> Option<Vec<u8>> {
        self.payloads.pop_front()
    }

    /// Tells of the packets that something has become known about: their
    /// numbers, and whether they have arrived.
    pub fn receipts(&mut self) -> Vec<(u32, bool)> {
        std::mem::take(&mut self.receipts)
    }

    /// Whether another packet would not be too much for the network. There is
    /// no need to ask before every packet, only before many.
    pub fn may_send(&mut self, now: f64) -> bool {
        let passed = (now - self.refilled).max(0.0);
        self.refilled = now;
        let most = (self.rate * 0.1).max(3.0 * MAX_PACKET as f64);
        self.allowance = (self.allowance + passed * self.rate).min(most);
        self.allowance > 0.0
    }

    /// How many bytes the next payload can have.
    pub fn room(&self) -> usize {
        self.outbox.waiting().next().map_or(MAX_PAYLOAD, |piece| MAX_PAYLOAD - PIECE_HEADER - piece.bytes.len())
    }

    /// Whether there are messages that no packet has taken along yet.
    pub fn has_waiting(&self) -> bool {
        self.outbox.waiting().next().is_some()
    }

    /// Seconds until an answer comes back.
    pub fn round_trip(&self) -> f64 {
        self.round_trip
    }

    /// Share of the packets that get lost on the way out.
    pub fn loss(&self) -> f64 {
        self.loss
    }

    /// Bytes that were sent and received.
    pub fn traffic(&self) -> (u64, u64) {
        (self.sent, self.received)
    }

    // ---- Packets ----

    pub(crate) fn has_gone_silent(&self, now: f64) -> bool {
        now - self.heard > PATIENCE
    }

    /// The next packet, with its number.
    pub(crate) fn pack(&mut self, now: f64, payload: &[u8]) -> (u32, Vec<u8>) {
        assert!(payload.len() <= self.room(), "a payload of {} bytes is too long", payload.len());
        let number = self.next;
        self.next += 1;
        let mut out = Writer::default();
        out.u8(kind::DATA);
        out.u64(self.id);
        out.u32(number);
        out.u32(self.newest);
        out.u32(self.before);
        out.u8(((now - self.newest_at) * 1000.0).clamp(0.0, 255.0) as u8);
        let mut room = MAX_PAYLOAD - payload.len();
        let mut pieces = Vec::new();
        for piece in self.outbox.waiting_mut() {
            let length = PIECE_HEADER + piece.bytes.len();
            if length > room {
                break;
            }
            room -= length;
            piece.carrier = Some(number);
            pieces.push(&*piece);
        }
        out.u8(pieces.len() as u8);
        for piece in pieces {
            out.u32(piece.offset);
            out.u16(piece.bytes.len() as u16);
            out.raw(&piece.bytes);
        }
        out.raw(payload);
        self.flying.push_back(Flight { number, sent: now });
        self.allowance -= (out.len() + ENVELOPE) as f64;
        self.sent += (out.len() + ENVELOPE) as u64;
        (number, out.bytes)
    }

    /// Takes a packet in, from right after its id. `None` if it makes no sense.
    pub(crate) fn unpack(&mut self, now: f64, mut input: Reader) -> Option<()> {
        self.received += (input.rest.len() + 9 + ENVELOPE) as u64;
        let number = input.u32()?;
        if number <= self.newest {
            return Some(());
        }
        let (newest, before, held) = (input.u32()?, input.u32()?, input.u8()?);
        if newest >= self.next {
            return None;
        }
        let mut pieces = Vec::new();
        for _ in 0..input.u8()? {
            let (offset, length) = (input.u32()?, input.u16()?);
            pieces.push((offset, input.raw(length.into())?));
        }
        for (offset, bytes) in pieces {
            self.inbox.take(offset, bytes)?;
        }

        let passed = number - self.newest;
        let known = if self.newest == 0 { 0 } else { u64::from(self.before) << 1 | 1 };
        self.before = known.checked_shl(passed - 1).unwrap_or(0) as u32;
        (self.newest, self.newest_at, self.heard) = (number, now, now);
        if !input.is_empty() {
            self.payloads.push_back(input.rest.to_vec());
        }
        self.settle(now, newest, before, f64::from(held) / 1000.0);
        Some(())
    }

    /// Learns which packets have arrived.
    fn settle(&mut self, now: f64, newest: u32, before: u32, held: f64) {
        while let Some(flight) = self.flying.front().filter(|flight| flight.number <= newest) {
            let (number, sent) = (flight.number, flight.sent);
            self.flying.pop_front();
            let age = newest - number;
            let has_arrived = age == 0 || age <= 32 && before >> (age - 1) & 1 == 1;
            if age == 0 {
                let took = (now - sent - held).max(0.0);
                self.round_trip += (took - self.round_trip) * 0.1;
                self.quickest = took.min(self.quickest + 0.0002);
            }
            self.loss += (f64::from(u8::from(!has_arrived)) - self.loss) * 0.02;
            self.receipts.push((number, has_arrived));
            self.outbox.settle(number, has_arrived);
        }
        if now - self.judged > 0.5 {
            self.judged = now;
            // Packets that wait somewhere on the way take longer and longer,
            // before they get lost.
            let is_crowded = self.round_trip > self.quickest * 1.5 + 0.05 || self.loss > 0.3;
            let rate = if is_crowded { self.rate * 0.8 } else { self.rate * 1.1 + 5e3 };
            self.rate = rate.clamp(SLOWEST, FASTEST);
        }
    }
}

impl Outbox {
    fn push(&mut self, message: &[u8]) {
        let mut out = Writer::default();
        out.block(message);
        let mut rest = &out.bytes[..];
        while !rest.is_empty() {
            let last = self.pieces.back_mut().filter(|last| last.carrier.is_none() && last.bytes.len() < MAX_PIECE);
            let last = match last {
                Some(last) => last,
                None => {
                    self.pieces.push_back(Piece { offset: self.end, bytes: Vec::new(), carrier: None });
                    self.pieces.back_mut().expect("just added")
                }
            };
            let (now, later) = rest.split_at(rest.len().min(MAX_PIECE - last.bytes.len()));
            last.bytes.extend_from_slice(now);
            self.end = self.end.wrapping_add(now.len() as u32);
            rest = later;
        }
    }

    /// Those that have to be sent, in order.
    fn waiting(&self) -> impl Iterator<Item = &Piece> {
        let first = self.pieces.front().map_or(0, |piece| piece.offset);
        let open = self.pieces.iter().take_while(move |piece| piece.offset.wrapping_sub(first) < WINDOW);
        open.filter(|piece| piece.carrier.is_none())
    }

    fn waiting_mut(&mut self) -> impl Iterator<Item = &mut Piece> {
        let first = self.pieces.front().map_or(0, |piece| piece.offset);
        let open = self.pieces.iter_mut().take_while(move |piece| piece.offset.wrapping_sub(first) < WINDOW);
        open.filter(|piece| piece.carrier.is_none())
    }

    fn settle(&mut self, number: u32, has_arrived: bool) {
        if has_arrived {
            self.pieces.retain(|piece| piece.carrier != Some(number));
        } else {
            for piece in self.pieces.iter_mut().filter(|piece| piece.carrier == Some(number)) {
                piece.carrier = None;
            }
        }
    }
}

impl Inbox {
    fn take(&mut self, offset: u32, bytes: &[u8]) -> Option<()> {
        let ahead = offset.wrapping_sub(self.end) as i32;
        if ahead >= (WINDOW + MAX_PIECE as u32) as i32 {
            return None;
        }
        if ahead + bytes.len() as i32 <= 0 {
            // Was there before.
            return Some(());
        }
        self.early.insert(offset, bytes.to_vec());
        while let Some((&offset, _)) = self.early.iter().find(|(offset, _)| offset.wrapping_sub(self.end) as i32 <= 0) {
            let bytes = self.early.remove(&offset).expect("just found");
            let known = self.end.wrapping_sub(offset) as usize;
            let new = bytes.get(known..).unwrap_or_default();
            self.started.extend_from_slice(new);
            self.end = self.end.wrapping_add(new.len() as u32);
        }
        let mut input = Reader::new(&self.started);
        let mut used = 0;
        while let Some(length) = input.size() {
            if length > MAX_MESSAGE {
                return None;
            }
            let Some(message) = input.raw(length) else { break };
            self.messages.push_back(message.to_vec());
            used = self.started.len() - input.rest.len();
        }
        self.started.drain(..used);
        Some(())
    }
}
