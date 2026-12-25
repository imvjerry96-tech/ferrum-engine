use std::net::SocketAddr;

use ferrum_core::{Reader, Writer};

use crate::{Connection, STRANGER_SIZE, Wire, host::say_goodbye, kind, secret};

/// Seconds between two calls to a host that has not answered.
const CALLING: f64 = 0.2;
/// Seconds after which it is no use to go on.
const TRYING: f64 = 10.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// Nobody has answered yet.
    Calling,
    /// The host has answered, but has not let us in yet.
    Knocking,
    Joined,
    /// It has ended, and why.
    Over(String),
}

/// Joins a [`Host`](crate::Host).
pub struct Guest {
    wire: Box<dyn Wire>,
    host: SocketAddr,
    protocol: u64,
    greeting: Vec<u8>,
    /// Tells the answers to our calls from those that strangers make up.
    name: u64,
    cookie: u64,
    stage: Stage,
    began: Option<f64>,
    called: f64,
    connection: Connection,
    /// When it last looked.
    now: f64,
}

/// The host need not wait for somebody who is gone.
impl Drop for Guest {
    fn drop(&mut self) {
        self.leave(self.now, "has left");
    }
}

impl Guest {
    /// The host gets to know the greeting as soon as we are in. It can have up
    /// to 900 bytes.
    pub fn new(wire: impl Wire + 'static, host: SocketAddr, protocol: u64, greeting: &[u8]) -> Self {
        assert!(greeting.len() <= 900, "a greeting of {} bytes is too long", greeting.len());
        Self {
            wire: Box::new(wire),
            host,
            protocol,
            greeting: greeting.to_vec(),
            name: secret(),
            cookie: 0,
            stage: Stage::Calling,
            began: None,
            called: f64::NEG_INFINITY,
            connection: Connection::new(0, host, 0.0),
            now: 0.0,
        }
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    /// Where the host is.
    pub fn host(&self) -> SocketAddr {
        self.host
    }

    /// Takes in what has arrived, and calls the host as long as that is needed.
    pub fn receive(&mut self, now: f64) {
        self.now = now;
        while let Some((from, bytes)) = self.wire.receive(now) {
            // Whatever makes no sense was not meant for us.
            let _ = self.take(now, from, &bytes);
        }
        let began = *self.began.get_or_insert(now);
        match self.stage {
            Stage::Calling | Stage::Knocking if now - began > TRYING => {
                self.stage = Stage::Over("nobody answers".to_owned());
            }
            Stage::Calling | Stage::Knocking if now - self.called >= CALLING => {
                self.called = now;
                self.call(now);
            }
            Stage::Joined if self.connection.has_gone_silent(now) => {
                self.stage = Stage::Over("the connection was lost".to_owned());
            }
            _ => {}
        }
    }

    fn call(&mut self, now: f64) {
        let mut out = Writer::default();
        let is_known = self.stage == Stage::Knocking;
        out.u8(if is_known { kind::ANSWER } else { kind::HELLO });
        out.u64(self.protocol);
        out.u64(self.name);
        if is_known {
            out.u64(self.cookie);
            out.block(&self.greeting);
        }
        out.bytes.resize(out.len().max(STRANGER_SIZE), 0);
        self.wire.send(now, self.host, &out.bytes);
    }

    fn take(&mut self, now: f64, from: SocketAddr, bytes: &[u8]) -> Option<()> {
        let mut input = Reader::new(bytes);
        match input.u8()? {
            kind::CHALLENGE if self.stage == Stage::Calling && input.u64()? == self.name => {
                self.cookie = input.u64()?;
                self.stage = Stage::Knocking;
                // Whoever calls everybody goes to the first that answers.
                self.host = from;
                self.connection = Connection::new(self.cookie, from, now);
                self.called = f64::NEG_INFINITY;
            }
            kind::REFUSAL if matches!(self.stage, Stage::Calling | Stage::Knocking) && input.u64()? == self.name => {
                self.stage = Stage::Over(input.text()?.to_owned());
            }
            kind::DATA if matches!(self.stage, Stage::Knocking | Stage::Joined) && input.u64()? == self.cookie => {
                self.connection.unpack(now, input)?;
                self.stage = Stage::Joined;
            }
            kind::GOODBYE if matches!(self.stage, Stage::Knocking | Stage::Joined) && input.u64()? == self.cookie => {
                self.stage = Stage::Over(input.text()?.to_owned());
            }
            _ => {}
        }
        Some(())
    }

    /// Of use once the stage is `Joined`.
    pub fn connection(&mut self) -> &mut Connection {
        &mut self.connection
    }

    /// Sends a packet with a payload, which may be empty, and as many waiting
    /// messages as fit in. Returns its number.
    pub fn send(&mut self, now: f64, payload: &[u8]) -> Option<u32> {
        if self.stage != Stage::Joined {
            return None;
        }
        let (number, bytes) = self.connection.pack(now, payload);
        self.wire.send(now, self.host, &bytes);
        Some(number)
    }

    /// Goes away. The host need not wait for us any more.
    pub fn leave(&mut self, now: f64, reason: &str) {
        if matches!(self.stage, Stage::Knocking | Stage::Joined) {
            say_goodbye(&mut *self.wire, now, &self.connection, reason);
        }
        if !matches!(self.stage, Stage::Over(_)) {
            self.stage = Stage::Over(reason.to_owned());
        }
    }
}
