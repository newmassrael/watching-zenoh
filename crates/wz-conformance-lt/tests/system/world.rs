// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the tests give the lower tester: a clock, a tap, and the other end of its links.

use std::io::{self, Read};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sce_rust_runtime::test::{Crossing, SystemAdapter, TestSystemFailure};
use wz_conformance_lt::adapter::{Environment, LiveAdapter};
use wz_conformance_lt::cancel::Cancel;
use wz_conformance_lt::clock::Clock;
use wz_conformance_lt::stream_link::{Framing, Heard, HeardBy, StreamLink};
use wz_conformance_lt::tap::{Direction, LinkTap, Tap, TappedLink};
use wz_host_test_support::stall::until;

/// A time no wait of these tests lasts.
pub const FOR_EVER: Duration = Duration::from_secs(24 * 3600);

/// The key of the link of [`linked`].
pub const KEY: usize = 3;

/// A clock that stands still.
struct Still;

impl Clock for Still {
    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
}

/// An environment no time ends anything in, whose tap is `tap`.
pub fn environment(tap: Option<Arc<dyn Tap>>) -> Environment {
    Environment {
        tap,
        ..Environment::on(Still, FOR_EVER, FOR_EVER)
    }
}

/// An adapter of no port yet in `environment`, which a run has started.
pub fn started(environment: Environment) -> LiveAdapter {
    let mut adapter = LiveAdapter::new(environment);
    adapter.start().expect("a start with nothing found");
    adapter
}

/// Close `adapter` as the run does last.
pub fn closed(adapter: LiveAdapter) -> Result<(), TestSystemFailure> {
    Box::new(adapter).close()
}

/// The failure `answered` is, in words.
pub fn said(answered: Result<(), TestSystemFailure>) -> String {
    answered.expect_err("a failure").to_string()
}

/// A listener on a port of the kernel's choice, and its address.
pub fn listening() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback");
    let address = listener.local_addr().expect("the listener's address");
    (listener, address)
}

/// A link of batches of the lower tester told to `tap` and cancelled by `cancel`, what it hears,
/// and the implementation's end of it.
pub fn linked(tap: Arc<dyn Tap>, cancel: &Cancel) -> (StreamLink, Receiver<Heard>, TcpStream) {
    let (listener, address) = listening();
    let lower = TcpStream::connect(address).expect("dial loopback");
    let (peer, _) = listener.accept().expect("accept");
    let (events, heard) = mpsc::channel();
    let tap = LinkTap {
        tap,
        port: "link".to_string(),
        interface: None,
    };
    let link = StreamLink::over(
        lower,
        Framing::Batch,
        Arc::new(Still),
        HeardBy {
            key: KEY,
            events,
            most: usize::MAX,
        },
        Some(tap),
        cancel,
    );
    (link.expect("the link"), heard, peer)
}

/// Everything `peer` was sent and did not read, once the lower tester has shut the link.
pub fn rest(peer: &mut TcpStream) -> Vec<u8> {
    peer.set_nonblocking(true).expect("a stream that is asked");
    let mut sent = Vec::new();
    until("the link's end", || match peer.read_to_end(&mut sent) {
        Ok(_) => true,
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => false,
        Err(error) => panic!("the link ended by {error}"),
    });
    sent
}

/// A tap that keeps the octets it is told.
#[derive(Default)]
pub struct Kept(Mutex<Vec<(Direction, Vec<u8>)>>);

impl Kept {
    /// What it was told so far, a read or a write at a time.
    pub fn told(&self) -> Vec<(Direction, Vec<u8>)> {
        self.0.lock().expect("a tap that did not panic").clone()
    }
}

impl Tap for Kept {
    fn octets(
        &self,
        _link: &TappedLink,
        direction: Direction,
        _at: Duration,
        octets: &[u8],
    ) -> io::Result<()> {
        let mut told = self.0.lock().expect("a tap that did not panic");
        told.push((direction, octets.to_vec()));
        Ok(())
    }
}

/// A tap that keeps nothing.
pub struct Full;

impl Tap for Full {
    fn octets(
        &self,
        _link: &TappedLink,
        _direction: Direction,
        _at: Duration,
        _octets: &[u8],
    ) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::StorageFull, "full"))
    }
}

/// `octets` as a message of the codec type `type_name`.
pub fn octets(type_name: &str, octets: &[u8]) -> Crossing {
    Crossing::Octets {
        type_name: type_name.to_string(),
        octets: octets.to_vec(),
    }
}

/// `body` with its length before it, as a batch.
pub fn batch(body: &[u8]) -> Vec<u8> {
    let length = u16::try_from(body.len()).expect("a body a length holds");
    let mut octets = length.to_le_bytes().to_vec();
    octets.extend_from_slice(body);
    octets
}
