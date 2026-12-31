// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The octets of a link as they cross it, handed to a tap beside the run.
//!
//! A tap is told of each read the lower tester made of a link and each write it made to it, with
//! the octets the socket gave or took and the instant of the run's clock: the length before a
//! message, both writes of a split, and a message read in as many pieces as the stack delivered
//! it in. A capture of the test link is a tap. A tap that cannot keep what it is told says so,
//! which is a fault of the test system ([`crate::fault::Fault::Untapped`]) and changes nothing on
//! the link.
//!
//! A tap may keep how the implementation ended a connection, too ([`Tap::ended`]), which no octet
//! shows.
//!
//! What a tap is told of one link in one direction is counted from 0, in the order it is told,
//! and a [`TapSpan`] names a message by the first and the last of those counts it crossed as.

use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::fault::Fault;
use crate::stream_link::Closed;

/// Which way octets crossed a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// The lower tester wrote them to the implementation.
    ToImplementation,
    /// The lower tester read them from the implementation.
    FromImplementation,
}

/// What carries the octets of a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carrier {
    /// A TCP connection.
    Tcp,
    /// UDP datagrams, each read or written whole.
    Udp,
}

/// The link octets crossed, which of a multicast group is told apart by way: it names the two
/// addresses of the datagram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TappedLink {
    /// The system port of the link.
    pub port: String,
    /// The implementation's interface the link runs over, as the test environment's PIXIT names
    /// it (`X-TEST-LINK-INTERFACE`): a label, which the lower tester binds nothing to. None for a
    /// link no PIXIT placed.
    pub interface: Option<String>,
    /// What carries them.
    pub carrier: Carrier,
    /// The lower tester's end of the connection; of a datagram read from a multicast group, the
    /// group.
    pub local: SocketAddr,
    /// The implementation's end of the connection; of a datagram written to a multicast group, the
    /// group.
    pub peer: SocketAddr,
}

/// What is told of the octets that cross the links.
///
/// It is called on the thread that read or wrote the octets, so a tap that blocks holds that link
/// for as long.
pub trait Tap: Send + Sync {
    /// `octets`, empty only for a datagram that holds none, crossed `link` `direction`, `at`
    /// after the run's logical 0 on the clock the adapter was made on, and at 0 where the run had not
    /// started: read just before a write
    /// and just after a read. A message the run receives is timed by the same reading as the read of its last piece, so
    /// the run's instant of it and the tap's are one.
    ///
    /// An error says the tap did not keep them. A refused call is counted as any other.
    fn octets(
        &self,
        link: &TappedLink,
        direction: Direction,
        at: Duration,
        octets: &[u8],
    ) -> io::Result<()>;

    /// The implementation ended `link`, a connection, `how`: read `at` after the run's logical 0,
    /// behind every octet of the link. An end the lower tester made itself is told to no tap.
    ///
    /// Provided as a tap that keeps octets alone. An error says the tap did not keep it, as of
    /// octets.
    fn ended(&self, link: &TappedLink, at: Duration, how: Closed) -> io::Result<()> {
        let _ = (link, at, how);
        Ok(())
    }
}

/// The reads or writes of one link that one message crossed as. Messages that a `join-next-write` had
/// leave together name one write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TapSpan {
    /// The system port of the link ([`TappedLink::port`]).
    pub link: String,
    /// Which way the message crossed.
    pub direction: Direction,
    /// The count of the message's first read or write, among those of the link in this
    /// direction, from 0.
    pub first: u64,
    /// The count of its last, `first` for a message that crossed whole.
    pub last: u64,
}

/// One message that reached the adapter from the run or the run from the adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crossed {
    /// The system port.
    pub port: String,
    /// Which way.
    pub direction: Direction,
    /// Where its octets are; none for a message no octets of a link carried: a value of an
    /// adapter control port, or a send that was not carried.
    pub octets: Option<TapSpan>,
    /// What kept a send from being carried; none for a message that crossed.
    pub unsent: Option<Fault>,
}

/// The messages that crossed the adapter, in the order they crossed, shared with the caller
/// while the run owns the adapter.
pub type Crossings = Arc<Mutex<Vec<Crossed>>>;

/// A tap, and how it names the link it is given to.
#[derive(Clone)]
pub struct LinkTap {
    /// The tap.
    pub tap: Arc<dyn Tap>,
    /// The link's system port.
    pub port: String,
    /// The implementation's interface, a label ([`TappedLink::interface`]).
    pub interface: Option<String>,
}
