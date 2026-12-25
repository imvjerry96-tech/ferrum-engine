use std::collections::BTreeSet;

use crate::*;

const PROTOCOL: u64 = 42;
const STEP: f64 = 1.0 / 60.0;

/// A host and guests in a network of the given weather.
struct Party {
    now: f64,
    air: Air,
    weather: Weather,
    host: Host,
    guests: Vec<Guest>,
    events: Vec<Event>,
}

impl Party {
    fn new(weather: Weather) -> Self {
        let air = Air::default();
        let host = Host::new(Rough::new(air.wire(), weather, 1), PROTOCOL, 3);
        Self { now: 0.0, air, weather, host, guests: Vec::new(), events: Vec::new() }
    }

    fn invite(&mut self, protocol: u64, greeting: &[u8]) -> usize {
        let wire = Rough::new(self.air.wire(), self.weather, 100 + self.guests.len() as u64);
        self.guests.push(Guest::new(wire, self.host.address(), protocol, greeting));
        self.guests.len() - 1
    }

    /// Lets one frame pass. Everybody sends what they are given.
    fn step(&mut self, mut payload: impl FnMut(Option<usize>) -> Vec<u8>) {
        self.now += STEP;
        self.events.extend(self.host.receive(self.now));
        for guest in self.host.guests().collect::<Vec<_>>() {
            self.host.send(self.now, guest, &payload(None));
        }
        for (index, guest) in self.guests.iter_mut().enumerate() {
            guest.receive(self.now);
            guest.send(self.now, &payload(Some(index)));
        }
    }

    fn run(&mut self, seconds: f64) {
        (0..(seconds / STEP) as usize).for_each(|_| self.step(|_| Vec::new()));
    }
}

const BAD: Weather = Weather { lag: 0.06, jitter: 0.03, loss: 0.2, copies: 0.1 };

#[test]
fn a_guest_joins_with_a_greeting_and_leaves_with_a_goodbye() {
    let mut party = Party::new(BAD);
    party.invite(PROTOCOL, b"Mai");
    party.run(2.0);
    assert_eq!(party.events, [Event::Joined(1, b"Mai".to_vec())]);
    assert_eq!(*party.guests[0].stage(), Stage::Joined);
    let round_trip = party.guests[0].connection().round_trip();
    assert!((0.12..0.2).contains(&round_trip), "{round_trip}");
    let now = party.now;
    party.guests[0].leave(now, "has to go");
    party.run(0.5);
    assert_eq!(party.events[1..], [Event::Left(1, "has to go".to_owned())]);
    assert_eq!(party.host.guests().count(), 0);
}

#[test]
fn whoever_cannot_join_learns_why() {
    let mut party = Party::new(Weather::default());
    let stranger = party.invite(PROTOCOL + 1, b"");
    party.run(1.0);
    let Stage::Over(reason) = party.guests[stranger].stage() else { panic!("was let in") };
    assert!(reason.contains("another version"), "{reason}");

    let all: Vec<_> = (0..4).map(|_| party.invite(PROTOCOL, b"")).collect();
    party.run(1.0);
    let inside = all.iter().filter(|guest| *party.guests[**guest].stage() == Stage::Joined).count();
    assert_eq!((inside, party.host.guests().count()), (3, 3));
    let Stage::Over(reason) = party.guests[all[3]].stage() else { panic!("was let in") };
    assert_eq!(reason, "the game is full");

    let mut lonely = Guest::new(party.air.wire(), "127.0.0.1:999".parse().unwrap(), PROTOCOL, b"");
    (0..1000).for_each(|frame| lonely.receive(f64::from(frame) * STEP));
    assert_eq!(*lonely.stage(), Stage::Over("nobody answers".to_owned()));
}

#[test]
fn both_sides_notice_when_the_other_is_gone() {
    let mut party = Party::new(Weather::default());
    party.invite(PROTOCOL, b"");
    party.invite(PROTOCOL, b"");
    party.run(1.0);
    // The first one is asked to leave, the second one pulls the plug.
    let now = party.now;
    party.host.dismiss(now, 1, "too loud");
    let nobody = Guest::new(party.air.wire(), "127.0.0.1:999".parse().unwrap(), PROTOCOL, b"");
    std::mem::forget(std::mem::replace(&mut party.guests[1], nobody));
    party.run(1.0);
    assert_eq!(*party.guests[0].stage(), Stage::Over("too loud".to_owned()));
    assert_eq!(party.host.guests().count(), 1, "it may still come back");
    party.run(25.0);
    assert_eq!(party.events.last(), Some(&Event::Left(2, "the connection was lost".to_owned())));

    party.invite(PROTOCOL, b"");
    party.run(1.0);
    assert_eq!(*party.guests[2].stage(), Stage::Joined);
    for frame in 0..1500 {
        party.guests[2].receive(party.now + f64::from(frame) * STEP);
    }
    assert_eq!(*party.guests[2].stage(), Stage::Over("the connection was lost".to_owned()));
}

#[test]
fn messages_arrive_complete_and_in_order_even_if_a_fifth_of_all_packets_does_not() {
    let mut party = Party::new(BAD);
    party.invite(PROTOCOL, b"");
    party.run(2.0);
    let message = |number: usize| vec![number as u8; [0, 3, 500, 40_000][number % 4]];
    for number in 0..60 {
        party.host.connection(1).unwrap().say(&message(number));
        party.guests[0].connection().say(&message(number + 1));
    }
    let (mut there, mut here) = (Vec::new(), Vec::new());
    for _ in 0..60 * 60 {
        party.step(|_| vec![7; 300]);
        here.extend(party.host.connection(1).unwrap().hear());
        there.extend(party.guests[0].connection().hear());
        party.guests[0].connection().payloads_are_read();
        party.host.connection(1).unwrap().payloads_are_read();
    }
    assert!(there == (0..60).map(message).collect::<Vec<_>>(), "{} arrived at the guest", there.len());
    assert!(here == (1..61).map(message).collect::<Vec<_>>(), "{} arrived at the host", here.len());
    assert!(!party.guests[0].connection().has_waiting());
}

#[test]
fn receipts_tell_exactly_which_payloads_were_taken_in() {
    let mut party = Party::new(BAD);
    party.invite(PROTOCOL, b"");
    party.run(2.0);
    let link = party.host.connection(1).unwrap();
    link.receipts();
    let (mut sent, mut known, mut came) = (Vec::new(), Vec::new(), Vec::new());
    for frame in 0..1200_u32 {
        party.now += STEP;
        party.host.receive(party.now);
        party.guests[0].receive(party.now);
        party.guests[0].send(party.now, &[]);
        let number = party.host.send(party.now, 1, &frame.to_le_bytes()).unwrap();
        sent.push((number, frame));
        known.extend(party.host.connection(1).unwrap().receipts());
        while let Some(payload) = party.guests[0].connection().payload() {
            came.push(u32::from_le_bytes(payload.try_into().unwrap()));
        }
    }
    assert!(came.is_sorted(), "what is late does not count");
    let frame_of = |number: u32| sent.iter().find(|(other, _)| *other == number).map(|(_, frame)| *frame);
    let told: BTreeSet<_> =
        known.iter().filter(|(_, arrived)| *arrived).filter_map(|(number, _)| frame_of(*number)).collect();
    let last = known.iter().filter_map(|(number, _)| frame_of(*number)).max().unwrap();
    assert!(last > 1150, "the sender knows about nearly all");
    let came: BTreeSet<_> = came.into_iter().filter(|frame| *frame <= last).collect();
    assert_eq!(told, came);
    assert!((600..1000).contains(&came.len()), "{} arrived", came.len());
}

#[test]
fn much_at_once_is_spread_over_time() {
    let mut party = Party::new(Weather { lag: 0.02, ..Weather::default() });
    party.invite(PROTOCOL, b"");
    party.run(1.0);
    party.host.connection(1).unwrap().say(&vec![1; 1 << 20]);
    let before = party.air.sent();
    let mut arrived = None;
    for frame in 0..60 * 20 {
        party.now += STEP;
        party.host.receive(party.now);
        while party.host.connection(1).unwrap().has_waiting() && party.host.connection(1).unwrap().may_send(party.now) {
            party.host.send(party.now, 1, &[]);
        }
        party.host.send(party.now, 1, &[]);
        party.guests[0].receive(party.now);
        party.guests[0].send(party.now, &[]);
        if frame == 59 {
            let speed = party.air.sent() - before;
            assert!((100_000..300_000).contains(&speed), "{speed} bytes in the first second");
        }
        if party.guests[0].connection().hear().is_some_and(|message| message.len() == 1 << 20) {
            arrived = Some(frame);
            break;
        }
    }
    let seconds = f64::from(arrived.expect("it arrives")) * STEP;
    assert!((2.0..6.0).contains(&seconds), "a megabyte took {seconds:.1} s");
}

/// Changes, cuts and invents packets.
struct Vandal<W> {
    inner: W,
    chance: u64,
}

impl<W: Wire> Wire for Vandal<W> {
    fn send(&mut self, now: f64, to: std::net::SocketAddr, bytes: &[u8]) {
        self.inner.send(now, to, bytes);
        for _ in 0..3 {
            self.chance = self.chance.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let random = (self.chance >> 20) as usize;
            let mut bytes = bytes.to_vec();
            match random % 4 {
                0 => bytes.truncate(random / 4 % (bytes.len() + 1)),
                1 => bytes.iter_mut().skip(random / 4 % 40).for_each(|byte| *byte = byte.wrapping_mul(31)),
                2 => {
                    let at = random / 4 % bytes.len();
                    bytes[at] ^= 1 << (random / 8 % 8);
                }
                _ => bytes.extend_from_slice(&random.to_le_bytes()),
            }
            self.inner.send(now, to, &bytes);
        }
    }

    fn receive(&mut self, now: f64) -> Option<(std::net::SocketAddr, Vec<u8>)> {
        self.inner.receive(now)
    }

    fn address(&self) -> std::net::SocketAddr {
        self.inner.address()
    }
}

#[test]
fn nonsense_neither_crashes_anybody_nor_lets_strangers_in() {
    let air = Air::default();
    let mut host = Host::new(Vandal { inner: air.wire(), chance: 1 }, PROTOCOL, 3);
    let mut guest = Guest::new(Vandal { inner: air.wire(), chance: 2 }, host.address(), PROTOCOL, b"hello");
    let mut stranger = air.wire();
    let mut events = Vec::new();
    for frame in 0..2000 {
        let now = f64::from(frame) * STEP;
        events.extend(host.receive(now));
        guest.receive(now);
        guest.connection().say(&[1; 100]);
        guest.send(now, &[1; 50]);
        for id in host.guests().collect::<Vec<_>>() {
            host.connection(id).unwrap().say(&[2; 700]);
            host.send(now, id, &[]);
        }
        let mut noise = vec![0xF1 + (frame % 6) as u8; 1100];
        noise.iter_mut().enumerate().skip(1).for_each(|(at, byte)| *byte = (at * frame as usize) as u8);
        stranger.send(now, host.address(), &noise);
        while guest.connection().hear().is_some() || guest.connection().payload().is_some() {}
    }
    let joined = events.iter().filter(|event| matches!(event, Event::Joined(..))).count();
    assert!(joined <= 1, "{events:?}");
}

#[test]
fn it_works_over_real_sockets() {
    let host = Socket::at_port(0).expect("a port is free");
    let address = std::net::SocketAddr::new("127.0.0.1".parse().unwrap(), host.address().port());
    let mut host = Host::new(host, PROTOCOL, 3);
    let mut guest = Guest::new(Socket::towards(address).unwrap(), address, PROTOCOL, b"");
    let started = std::time::Instant::now();
    let mut answer = None;
    while answer.is_none() && started.elapsed().as_secs() < 10 {
        let now = started.elapsed().as_secs_f64();
        for event in host.receive(now) {
            if let Event::Joined(id, _) = event {
                host.connection(id).unwrap().say("xin chào".as_bytes());
            }
        }
        for id in host.guests().collect::<Vec<_>>() {
            host.send(now, id, &[]);
        }
        guest.receive(now);
        guest.send(now, &[]);
        answer = guest.connection().hear();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(answer.as_deref(), Some("xin chào".as_bytes()));
}

impl Connection {
    fn payloads_are_read(&mut self) {
        while self.payload().is_some() {}
    }
}
