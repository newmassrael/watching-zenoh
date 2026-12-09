// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A TCP relay that keeps both byte streams of the one connection it carries, so a test reads
//! what crossed a link from outside both ends: neither session is asked what it sent.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Every byte one direction of the connection carried, in order.
type Stream = Arc<Mutex<Vec<u8>>>;

/// A relay in front of one listening port ([`StreamRelay::start`]).
pub struct StreamRelay {
    port: u16,
    from_dialer: Stream,
    from_listener: Stream,
}

impl StreamRelay {
    /// Listen on a loopback port of its own and carry the first connection made to it to
    /// `listener_port` on the loopback address, keeping what each side sent. One connection
    /// only: a second would interleave two sessions' streams.
    pub fn start(listener_port: u16) -> Self {
        let relay = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind the relay");
        let port = relay.local_addr().expect("the relay's address").port();
        let from_dialer = Stream::default();
        let from_listener = Stream::default();
        let (up, down) = (Arc::clone(&from_dialer), Arc::clone(&from_listener));
        std::thread::spawn(move || {
            let Ok((dialer, _)) = relay.accept() else {
                return;
            };
            let Ok(listener) = TcpStream::connect((Ipv4Addr::LOCALHOST, listener_port)) else {
                return;
            };
            let (dialer_in, listener_in) = (
                dialer.try_clone().expect("the dialer's socket"),
                listener.try_clone().expect("the listener's socket"),
            );
            std::thread::spawn(move || carry(dialer_in, listener, &up));
            carry(listener_in, dialer, &down);
        });
        Self {
            port,
            from_dialer,
            from_listener,
        }
    }

    /// The port a dialer connects to in place of the listener's.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The bytes each side has sent so far: the dialer's, then the listener's.
    pub fn lengths(&self) -> (usize, usize) {
        (
            self.from_dialer.lock().expect("the stream").len(),
            self.from_listener.lock().expect("the stream").len(),
        )
    }

    /// What each side sent from the offsets `from` to the offsets `to` (as [`Self::lengths`]
    /// gave them): the dialer's, then the listener's.
    pub fn between(&self, from: (usize, usize), to: (usize, usize)) -> (Vec<u8>, Vec<u8>) {
        (
            self.from_dialer.lock().expect("the stream")[from.0..to.0].to_vec(),
            self.from_listener.lock().expect("the stream")[from.1..to.1].to_vec(),
        )
    }

    /// Wait until neither stream has grown for `quiet`, and answer [`Self::lengths`] then; a
    /// wait past `bound` panics, naming a link that never fell silent.
    pub fn settled(&self, quiet: Duration, bound: Duration) -> (usize, usize) {
        let deadline = Instant::now() + bound;
        let mut seen = self.lengths();
        let mut since = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(10));
            let now = self.lengths();
            if now != seen {
                seen = now;
                since = Instant::now();
            } else if since.elapsed() >= quiet {
                return seen;
            }
            assert!(Instant::now() < deadline, "the link never fell silent");
        }
    }
}

/// Copy `from` to `to` until either ends, keeping every byte in `kept` before it is passed on.
fn carry(mut from: TcpStream, mut to: TcpStream, kept: &Mutex<Vec<u8>>) {
    let mut buf = [0u8; 16 * 1024];
    loop {
        match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                kept.lock()
                    .expect("the stream")
                    .extend_from_slice(&buf[..n]);
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
    let _ = to.shutdown(Shutdown::Write);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both directions are carried and kept, each in order, and the offsets read back are the
    /// bytes sent. Turned red by a relay that keeps one direction under the other's name.
    #[test]
    fn a_relay_keeps_what_each_side_sent() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let relay = StreamRelay::start(listener.local_addr().expect("addr").port());
        let mut dialer = TcpStream::connect((Ipv4Addr::LOCALHOST, relay.port())).expect("dial");
        let (mut accepted, _) = listener.accept().expect("accept");
        dialer.write_all(b"up").expect("write");
        let mut two = [0u8; 2];
        accepted.read_exact(&mut two).expect("read");
        assert_eq!(&two, b"up");
        accepted.write_all(b"down!").expect("write");
        let mut five = [0u8; 5];
        dialer.read_exact(&mut five).expect("read");
        assert_eq!(&five, b"down!");
        let end = relay.settled(Duration::from_millis(50), Duration::from_secs(5));
        assert_eq!(end, (2, 5));
        assert_eq!(
            relay.between((0, 0), end),
            (b"up".to_vec(), b"down!".to_vec())
        );
        assert_eq!(relay.between((1, 4), end), (b"p".to_vec(), b"!".to_vec()));
    }
}
