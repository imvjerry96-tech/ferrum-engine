//! A room two computers meet in when neither can answer the other.
//!
//! The relay keeps no state beyond the two sockets that spoke to it first and
//! forwards everything between them, unchanged. A handshake that would work
//! between two addresses works through the relay the same way.

use std::net::{SocketAddr, UdpSocket};

/// Forwards between the first two sockets, forever, or until the port closes.
pub fn relay(port: u16) -> std::io::Result<()> {
    let socket = UdpSocket::bind(("0.0.0.0", port))?;
    println!("relay listening on {}", socket.local_addr()?);
    let mut first: Option<SocketAddr> = None;
    let mut second: Option<SocketAddr> = None;
    let mut bytes = [0u8; 65_535];
    loop {
        let (length, from) = socket.recv_from(&mut bytes)?;
        let other = match (first, second) {
            (Some(one), Some(two)) => {
                if from == one {
                    Some(two)
                } else if from == two {
                    Some(one)
                } else {
                    // A third socket: the room holds two.
                    None
                }
            }
            (None, _) => {
                first = Some(from);
                second
            }
            (Some(one), None) => {
                // The same socket speaking twice is one guest, not two.
                if from == one {
                    None
                } else {
                    second = Some(from);
                    Some(one)
                }
            }
        };
        if let Some(to) = other {
            let _ = socket.send_to(&bytes[..length], to);
        }
    }
}
