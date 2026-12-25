use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    io::{self, ErrorKind},
    net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket},
    rc::Rc,
};

/// Carries packets, or loses them. Never waits.
pub trait Wire {
    fn send(&mut self, now: f64, to: SocketAddr, bytes: &[u8]);
    fn receive(&mut self, now: f64) -> Option<(SocketAddr, Vec<u8>)>;
    /// How others reach it, as far as it knows.
    fn address(&self) -> SocketAddr;
}

impl Wire for Box<dyn Wire> {
    fn send(&mut self, now: f64, to: SocketAddr, bytes: &[u8]) {
        (**self).send(now, to, bytes);
    }

    fn receive(&mut self, now: f64) -> Option<(SocketAddr, Vec<u8>)> {
        (**self).receive(now)
    }

    fn address(&self) -> SocketAddr {
        (**self).address()
    }
}

/// A real one.
pub struct Socket(UdpSocket);

impl Socket {
    /// For a host, whom others have to find.
    pub fn at_port(port: u16) -> io::Result<Self> {
        Self::bind((Ipv4Addr::UNSPECIFIED, port).into())
    }

    /// For a guest that is going to call this address.
    pub fn towards(address: SocketAddr) -> io::Result<Self> {
        Self::bind(match address {
            SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            SocketAddr::V6(_) => (std::net::Ipv6Addr::UNSPECIFIED, 0).into(),
        })
    }

    fn bind(address: SocketAddr) -> io::Result<Self> {
        let socket = UdpSocket::bind(address)?;
        socket.set_nonblocking(true)?;
        socket.set_broadcast(true)?;
        Ok(Self(socket))
    }
}

impl Wire for Socket {
    fn send(&mut self, _: f64, to: SocketAddr, bytes: &[u8]) {
        // Whatever goes wrong here is the same as a packet that gets lost.
        drop(self.0.send_to(bytes, to));
    }

    fn receive(&mut self, _: f64) -> Option<(SocketAddr, Vec<u8>)> {
        let mut bytes = [0; 2048];
        loop {
            match self.0.recv_from(&mut bytes) {
                Ok((length, from)) => return Some((from, bytes[..length].to_vec())),
                Err(error) if error.kind() == ErrorKind::WouldBlock => return None,
                // Tells of a packet sent earlier that found nobody, such as a
                // goodbye to somebody who has left as well.
                Err(error) if error.kind() == ErrorKind::ConnectionReset => {}
                Err(error) if error.kind() == ErrorKind::ConnectionRefused => {}
                Err(_) => return None,
            }
        }
    }

    fn address(&self) -> SocketAddr {
        self.0.local_addr().unwrap_or_else(|_| (Ipv4Addr::UNSPECIFIED, 0).into())
    }
}

/// The address of this computer in its own network, for telling friends. No
/// packet is sent to find it out.
pub fn own_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // Addresses like this one are set aside for examples.
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    Some(socket.local_addr().ok()?.ip()).filter(|address| !address.is_unspecified())
}

/// Finds the address that somebody typed: a number or a name, with a port or
/// without. `lan` is anybody in the same network.
pub fn resolve(text: &str, usual_port: u16) -> Result<SocketAddr, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("an address is needed, such as 192.168.1.20".to_owned());
    }
    if text.eq_ignore_ascii_case("lan") {
        return Ok((Ipv4Addr::BROADCAST, usual_port).into());
    }
    if let Ok(address) = text.parse() {
        return Ok(address);
    }
    if let Ok(address) = text.parse::<IpAddr>() {
        return Ok((address, usual_port).into());
    }
    if !text.chars().all(|letter| letter.is_alphanumeric() || ".:-_".contains(letter)) {
        return Err(format!("`{text}` is not an address; it looks like 192.168.1.20"));
    }
    let named = |text: &str| if text.contains(':') { text.to_owned() } else { format!("{text}:{usual_port}") };
    let found: Vec<_> = named(text).to_socket_addrs().map_err(|error| format!("`{text}`: {error}"))?.collect();
    // Hosts wait at addresses of the old kind.
    let best = found.iter().find(|address| address.is_ipv4()).or(found.first());
    best.copied().ok_or_else(|| format!("`{text}` has no address"))
}

/// A network without any computers but this one, where nothing gets lost.
#[derive(Clone, Default)]
pub struct Air(Rc<RefCell<Sky>>);

type Mailbox = VecDeque<(SocketAddr, Vec<u8>)>;

#[derive(Default)]
struct Sky {
    boxes: HashMap<SocketAddr, Mailbox>,
    sent: u64,
}

impl Air {
    /// A place in this network that packets can be sent to.
    pub fn wire(&self) -> AirWire {
        let sky = &mut *self.0.borrow_mut();
        let address = (Ipv4Addr::LOCALHOST, sky.boxes.len() as u16 + 1).into();
        sky.boxes.insert(address, Mailbox::new());
        AirWire { air: self.clone(), address }
    }

    /// How many bytes went through it.
    pub fn sent(&self) -> u64 {
        self.0.borrow().sent
    }
}

pub struct AirWire {
    air: Air,
    address: SocketAddr,
}

impl Wire for AirWire {
    fn send(&mut self, _: f64, to: SocketAddr, bytes: &[u8]) {
        let sky = &mut *self.air.0.borrow_mut();
        sky.sent += bytes.len() as u64;
        if let Some(mailbox) = sky.boxes.get_mut(&to) {
            mailbox.push_back((self.address, bytes.to_vec()));
        }
    }

    fn receive(&mut self, _: f64) -> Option<(SocketAddr, Vec<u8>)> {
        self.air.0.borrow_mut().boxes.get_mut(&self.address)?.pop_front()
    }

    fn address(&self) -> SocketAddr {
        self.address
    }
}

/// How bad a network is. The default is perfect.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Weather {
    /// Seconds that every packet takes.
    pub lag: f64,
    /// Up to so many seconds more, different for each. That way packets also
    /// overtake each other.
    pub jitter: f64,
    /// Share of the packets that never arrive, from 0 to 1.
    pub loss: f64,
    /// Share of the packets that arrive twice.
    pub copies: f64,
}

/// Makes the network worse for all that is sent through it, the same way every
/// time.
pub struct Rough<W> {
    inner: W,
    pub weather: Weather,
    chance: u64,
    waiting: Vec<(f64, SocketAddr, Vec<u8>)>,
}

impl<W: Wire> Rough<W> {
    pub fn new(inner: W, weather: Weather, seed: u64) -> Self {
        Self { inner, weather, chance: seed, waiting: Vec::new() }
    }

    /// From 0 up to 1.
    fn random(&mut self) -> f64 {
        // SplitMix64 by Sebastiano Vigna.
        self.chance = self.chance.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.chance;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((x ^ (x >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn let_go(&mut self, now: f64) {
        // Those that should have arrived first go first.
        self.waiting.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ready = self.waiting.partition_point(|(when, ..)| *when <= now);
        for (_, to, bytes) in self.waiting.drain(..ready) {
            self.inner.send(now, to, &bytes);
        }
    }
}

impl<W: Wire> Wire for Rough<W> {
    fn send(&mut self, now: f64, to: SocketAddr, bytes: &[u8]) {
        let copies = if self.random() < self.weather.copies { 2 } else { 1 };
        for _ in 0..copies {
            let (is_lost, late) = (self.random() < self.weather.loss, self.random() * self.weather.jitter);
            if !is_lost {
                self.waiting.push((now + self.weather.lag + late, to, bytes.to_vec()));
            }
        }
        self.let_go(now);
    }

    fn receive(&mut self, now: f64) -> Option<(SocketAddr, Vec<u8>)> {
        self.let_go(now);
        self.inner.receive(now)
    }

    fn address(&self) -> SocketAddr {
        self.inner.address()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses_are_understood() {
        let found = |text: &str| resolve(text, 7777).map(|address| address.to_string());
        assert_eq!(found("192.168.1.20").unwrap(), "192.168.1.20:7777");
        assert_eq!(found(" 10.0.0.5:9000 ").unwrap(), "10.0.0.5:9000");
        assert_eq!(found("::1").unwrap(), "[::1]:7777");
        assert_eq!(found("localhost").unwrap(), "127.0.0.1:7777");
        assert_eq!(found("LAN").unwrap(), "255.255.255.255:7777");
        assert!(found("").unwrap_err().contains("192.168.1.20"));
        assert!(found("no such place").is_err());
    }

    #[test]
    fn a_rough_network_loses_and_delays_as_it_is_told() {
        let air = Air::default();
        let mut far = air.wire();
        let weather = Weather { lag: 0.1, jitter: 0.05, loss: 0.25, copies: 0.1 };
        let mut near = Rough::new(air.wire(), weather, 7);
        for number in 0..1000_u32 {
            near.send(0.0, far.address(), &number.to_le_bytes());
        }
        assert_eq!(far.receive(0.0), None);
        near.receive(0.099);
        assert_eq!(far.receive(0.099), None, "nothing is that fast");
        near.receive(0.151);
        let came: Vec<_> = std::iter::from_fn(|| far.receive(0.151)).map(|(_, bytes)| bytes).collect();
        assert!((750..900).contains(&came.len()), "{} arrived", came.len());
        assert!(!came.is_sorted(), "some have overtaken others");
    }
}
