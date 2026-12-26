use std::{
    hash::{BuildHasher, RandomState},
    net::SocketAddr,
};

use ferrum_core::{Reader, Writer};

use crate::{Connection, GOODBYES, STRANGER_SIZE, Wire, kind};

/// Tells guests apart. The first one is 1, and no number is used twice.
pub type GuestId = u32;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Somebody new is there, with what they had to say about themselves.
    Joined(GuestId, Vec<u8>),
    /// Somebody is gone, and why.
    Left(GuestId, String),
}

/// Waits for guests and keeps in touch with them.
pub struct Host {
    wire: Box<dyn Wire>,
    /// Only guests with the same number can join.
    protocol: u64,
    most: usize,
    links: Vec<(GuestId, Connection)>,
    last: GuestId,
    /// Turns an address into a number that only this host can know.
    secret: RandomState,
    events: Vec<Event>,
    /// When it last looked.
    now: f64,
    /// A relay guests behind a router can reach, if there is one.
    via: Option<SocketAddr>,
    /// When the relay last heard from us.
    called: f64,
}

/// Nobody has to wait for a host that is gone.
impl Drop for Host {
    fn drop(&mut self) {
        self.close(self.now, "the host has left the game");
    }
}

impl Host {
    /// `protocol` tells games and versions of them apart. At most `most` guests
    /// can be there at the same time.
    pub fn new(wire: impl Wire + 'static, protocol: u64, most: usize) -> Self {
        Self {
            wire: Box::new(wire),
            protocol,
            most,
            links: Vec::new(),
            last: 0,
            secret: RandomState::new(),
            events: Vec::new(),
            now: 0.0,
            via: None,
            called: 0.0,
        }
    }

    /// Introduces the host to a relay, so a guest behind a router that the
    /// host cannot answer can still be reached through it.
    pub fn via(&mut self, address: SocketAddr) {
        self.via = Some(address);
    }

    pub fn address(&self) -> SocketAddr {
        self.wire.address()
    }

    /// Takes in what has arrived. Everything else is found at the connections.
    pub fn receive(&mut self, now: f64) -> Vec<Event> {
        self.now = now;
        if let Some(via) = self.via {
            if now - self.called >= 0.5 {
                self.called = now;
                self.wire.send(now, via, b"reg");
            }
        }
        while let Some((from, bytes)) = self.wire.receive(now) {
            // Whatever makes no sense was not meant for us.
            let _ = self.take(now, from, &bytes);
        }
        for (guest, _) in self.links.extract_if(.., |(_, link)| link.has_gone_silent(now)) {
            self.events.push(Event::Left(guest, "the connection was lost".to_owned()));
        }
        std::mem::take(&mut self.events)
    }

    fn take(&mut self, now: f64, from: SocketAddr, bytes: &[u8]) -> Option<()> {
        let mut input = Reader::new(bytes);
        let kind = input.u8()?;
        match kind {
            kind::HELLO | kind::ANSWER => {
                let (protocol, name) = (input.u64()?, input.u64()?);
                if bytes.len() < STRANGER_SIZE {
                    return None;
                }
                let cookie = self.secret.hash_one((from, name));
                if protocol != self.protocol {
                    self.refuse(now, from, name, "the host plays another game, or another version of it");
                } else if kind == kind::HELLO {
                    let mut out = Writer::default();
                    out.u8(kind::CHALLENGE);
                    out.u64(name);
                    out.u64(cookie);
                    self.wire.send(now, from, &out.bytes);
                } else if input.u64()? == cookie {
                    let greeting = input.block()?.to_vec();
                    self.welcome(now, from, name, cookie, greeting);
                }
            }
            kind::DATA => {
                let id = input.u64()?;
                let (_, link) = self.links.iter_mut().find(|(_, link)| link.id == id)?;
                link.unpack(now, input)?;
                // Some networks change the address of a computer now and then.
                link.address = from;
            }
            kind::GOODBYE => {
                let id = input.u64()?;
                let at = self.links.iter().position(|(_, link)| link.id == id)?;
                let (guest, _) = self.links.remove(at);
                self.events.push(Event::Left(guest, input.text()?.to_owned()));
            }
            _ => {}
        }
        Some(())
    }

    fn welcome(&mut self, now: f64, from: SocketAddr, name: u64, id: u64, greeting: Vec<u8>) {
        if self.links.iter().any(|(_, link)| link.id == id) {
            return;
        }
        // Somebody whose program was started again.
        if let Some(at) = self.links.iter().position(|(_, link)| link.address == from) {
            let (guest, _) = self.links.remove(at);
            self.events.push(Event::Left(guest, "started again".to_owned()));
        }
        if self.links.len() >= self.most {
            self.refuse(now, from, name, "the game is full");
            return;
        }
        self.last += 1;
        self.links.push((self.last, Connection::new(id, from, now)));
        self.events.push(Event::Joined(self.last, greeting));
    }

    fn refuse(&mut self, now: f64, to: SocketAddr, name: u64, reason: &str) {
        let mut out = Writer::default();
        out.u8(kind::REFUSAL);
        out.u64(name);
        out.text(reason);
        self.wire.send(now, to, &out.bytes);
    }

    pub fn guests(&self) -> impl Iterator<Item = GuestId> {
        self.links.iter().map(|(guest, _)| *guest)
    }

    pub fn connection(&mut self, guest: GuestId) -> Option<&mut Connection> {
        self.links.iter_mut().find(|(other, _)| *other == guest).map(|(_, link)| link)
    }

    /// Sends a packet with a payload, which may be empty, and as many waiting
    /// messages as fit in. Returns its number.
    pub fn send(&mut self, now: f64, guest: GuestId, payload: &[u8]) -> Option<u32> {
        let (_, link) = self.links.iter_mut().find(|(other, _)| *other == guest)?;
        let (number, bytes) = link.pack(now, payload);
        self.wire.send(now, link.address, &bytes);
        Some(number)
    }

    /// Asks a guest to leave.
    pub fn dismiss(&mut self, now: f64, guest: GuestId, reason: &str) {
        let Some(at) = self.links.iter().position(|(other, _)| *other == guest) else { return };
        let (_, link) = self.links.remove(at);
        say_goodbye(&mut *self.wire, now, &link, reason);
    }

    /// Asks everybody to leave.
    pub fn close(&mut self, now: f64, reason: &str) {
        for (_, link) in std::mem::take(&mut self.links) {
            say_goodbye(&mut *self.wire, now, &link, reason);
        }
    }
}

pub(crate) fn say_goodbye(wire: &mut dyn Wire, now: f64, link: &Connection, reason: &str) {
    let mut out = Writer::default();
    out.u8(kind::GOODBYE);
    out.u64(link.id);
    out.text(reason);
    (0..GOODBYES).for_each(|_| wire.send(now, link.address, &out.bytes));
}
