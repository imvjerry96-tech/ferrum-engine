//! Two computers, as two programs, over real sockets.

use std::{
    io::Read,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn program() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_rivet"))
}

/// Starts one program and waits for it, so a hung game fails the test instead
/// of hanging the machine.
fn run(args: &[&str], limit: Duration) -> String {
    let mut child = Command::new(program())
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the game starts");
    let started = Instant::now();
    loop {
        match child.try_wait().expect("the child is asked") {
            Some(status) => {
                let mut out = String::new();
                child.stdout.as_mut().unwrap().read_to_string(&mut out).unwrap();
                let mut err = String::new();
                child.stderr.as_mut().unwrap().read_to_string(&mut err).unwrap();
                if !status.success() {
                    eprintln!("FAILED {args:?}: {status}\n{err}");
                }
                assert!(status.success(), "{args:?} ended with {status}");
                if !err.trim().is_empty() {
                    eprintln!("STDERR {args:?}:\n{err}");
                }
                return out;
            }
            None if started.elapsed() > limit => {
                child.kill().unwrap();
                panic!("{args:?} ran past {limit:?}");
            }
            None => thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Kills the host when the test ends or panics, so no leftover holds the port.
struct HostGuard(std::process::Child);

impl Drop for HostGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    let probe = std::net::UdpSocket::bind(("0.0.0.0", 0)).expect("a port is free");
    probe.local_addr().expect("the port has a number").port()
}

fn robots(text: &str) -> usize {
    text.lines().filter(|line| line.contains("(Robot)")).count()
}

fn seconds(text: &str) -> f32 {
    text.lines()
        .find_map(|line| line.strip_prefix("time ").and_then(|rest| rest.split(' ').next()?.parse::<f32>().ok()))
        .unwrap_or(0.0)
}

#[test]
#[ignore = "three programs over real sockets; run with --ignored on a quiet one"]
fn a_relay_carries_a_handshake_between_two_programs() {
    let relay_port = free_port();
    let relay_address = format!("127.0.0.1:{relay_port}");
    let relay = Command::new(program())
        .args(["--headless", "--mute", "--relay", &relay_port.to_string()])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the relay starts");
    let _relay = HostGuard(relay);
    thread::sleep(Duration::from_millis(300));
    let host_port = free_port();
    let host = Command::new(program())
        .args([
            "--headless",
            "--mute",
            "--host",
            "--port",
            &host_port.to_string(),
            "--via",
            &relay_address,
            "--exit-after",
            "45",
        ])
        .spawn()
        .expect("the host starts");
    let _host = HostGuard(host);
    thread::sleep(Duration::from_millis(800));
    let mut last = String::new();
    let mut joined = None;
    for attempt in 1..=5 {
        last = run(
            &[
                "--headless",
                "--mute",
                "--join",
                &relay_address,
                "--exit-after",
                "8",
                "--dump-state",
            ],
            Duration::from_secs(60),
        );
        if robots(&last) >= 2 {
            joined = Some(last.clone());
            break;
        }
        eprintln!("guest attempt {attempt} did not join through the relay; trying again");
    }
    let guest = joined.unwrap_or_else(|| panic!("no guest joined through the relay:\n{last}"));
    assert!(robots(&guest) >= 2, "the guest sees both robots:\n{guest}");
}

#[test]
#[ignore = "rivet-to-rivet loopback drops packets on a busy machine; run with --ignored on a quiet one"]
fn two_programs_share_one_game_over_real_sockets() {
    let port = free_port();
    let address = format!("127.0.0.1:{port}");
    let host = Command::new(program())
        .args([
            "--headless",
            "--mute",
            "--host",
            "--port",
            &port.to_string(),
            "--exit-after",
            "45",
        ])
        .spawn()
        .expect("the host starts");
    let _host = HostGuard(host);
    thread::sleep(Duration::from_millis(500));
    let mut last = String::new();
    let mut joined = None;
    for attempt in 1..=5 {
        last = run(
            &[
                "--headless",
                "--mute",
                "--join",
                &address,
                "--exit-after",
                "8",
                "--dump-state",
            ],
            Duration::from_secs(60),
        );
        if robots(&last) >= 2 {
            joined = Some(last.clone());
            break;
        }
        eprintln!("guest attempt {attempt} did not join; trying again");
    }
    let guest = joined.unwrap_or_else(|| panic!("no guest joined over real sockets:\n{last}"));
    assert!(seconds(&guest) > 4.0, "the guest played: {guest}");
    assert!(robots(&guest) >= 2, "the guest sees both robots:\n{guest}");
}