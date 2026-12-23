// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The octets of a link as they cross it, handed to a tap beside the run.
//!
//! A tap is told of each read the lower tester made of a link and each write it made to it, with
//! the octets the socket gave or took and the instant of the run's clock: the length before a
//! message, both writes of a split, and a message read in as many pieces as the stack delivered
//! it in. Nothing a tap does reaches the run; a capture of the test link is one.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

/// Which way octets crossed a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// The lower tester wrote them to the implementation.
    ToImplementation,
    /// The lower tester read them from the implementation.
    FromImplementation,
}

/// The link octets crossed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TappedLink {
    /// The system port of the link.
    pub port: String,
    /// The implementation's interface the link runs over, as the test environment's PIXIT names
    /// it (`X-TEST-LINK-INTERFACE`): a label, which the lower tester binds nothing to. None for a
    /// link no PIXIT placed.
    pub interface: Option<String>,
    /// The lower tester's end of the connection.
    pub local: SocketAddr,
    /// The implementation's end of the connection.
    pub peer: SocketAddr,
}

/// What is told of the octets that cross the links.
///
/// It is called on the thread that read or wrote the octets, so a tap that blocks holds that link
/// for as long.
pub trait Tap: Send + Sync {
    /// `octets`, never empty, crossed `link` `direction`, `at` after the run's logical 0 on
    /// the clock the adapter was made on: read just before a write and just after a read. A
    /// message the run receives is timed by the same reading as the read of its last piece, so
    /// the run's instant of it and the tap's are one.
    fn octets(&self, link: &TappedLink, direction: Direction, at: Duration, octets: &[u8]);
}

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
