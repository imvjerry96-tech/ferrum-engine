//! Packets between computers: the part of Unreal's `NetCore` and
//! `PacketHandler` that knows nothing about games.
//!
//! Everything goes over UDP. A [`Host`] waits for any number of [`Guest`]s.
//! Each pair of them has a [`Connection`], over which go
//!
//! * messages that all arrive, in the order in which they were sent, and
//! * payloads that may get lost. The sender learns which ones did, so that it
//!   can send newer values instead of the same ones again.
//!
//! Time is always given from outside and [`Wire`] can be a make-believe
//! network, so that a test with a bad connection takes no time and has the same
//! result every time.
//!
//! Nothing is encrypted. Whoever can read the packets on their way knows what
//! is played, and could take part in it. Nobody else can.

mod connection;
mod guest;
mod relay;
mod host;
mod wire;

pub use connection::{Connection, MAX_PAYLOAD};
pub use relay::relay;
pub use guest::{Guest, Stage};
pub use host::{Event, GuestId, Host};
pub use wire::{Air, AirWire, Rough, Socket, Weather, Wire, own_address, resolve};

/// Where games wait for guests, unless they are told otherwise.
pub const PORT: u16 = 7777;

/// First bytes of a packet. Everything after them is up to its kind.
mod kind {
    pub const HELLO: u8 = 0xF1;
    pub const CHALLENGE: u8 = 0xF2;
    pub const ANSWER: u8 = 0xF3;
    pub const REFUSAL: u8 = 0xF4;
    pub const DATA: u8 = 0xF5;
    pub const GOODBYE: u8 = 0xF6;
}

/// Packets of strangers have to be at least as long as this. Otherwise somebody
/// could make a host flood another computer by sending little in its name.
const STRANGER_SIZE: usize = 1000;

/// Seconds without a word after which the other side counts as gone.
const PATIENCE: f64 = 20.0;

/// How often a goodbye is said, since nobody answers it.
const GOODBYES: usize = 4;

/// A number that nobody can guess.
fn secret() -> u64 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(std::time::Instant::now())
}

#[cfg(test)]
mod tests;
