// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lower tester's system adapter of the zenoh conformance test suite.
//!
//! In the coordinated test method (ISO/IEC 9646-2) the lower tester drives the implementation's
//! wire. Its test components send and receive values; this crate is the side of the test system
//! under them that owns the transport (docs/SCE_TEST_PROFILE.md section 12.2 of SCE, the system
//! adapter): the test link, and what a component asks of the link on its adapter control port,
//! which no message on the link says (docs/design/conformance-adapter-control.md).
//!
//! - [`stream_link`]: a link that does not keep message boundaries, framed by the length before
//!   each message, with the split write and the end it reports.
//! - [`clock`]: the run's logical clock, and the clock a live run is timed by.
//! - [`adapter`]: the system adapter of a live run over the test links, the channel of the test
//!   management protocol and the adapter control ports.
//! - [`pixit`]: where one test environment places a test link.
//! - [`tap`]: the octets of the links as they cross, told to a tap beside the run.
//!
//! It is built on `std`, the SCE Rust runtime's `test` module, and `socket2` for a dial from a
//! chosen source address, and on nothing of any implementation: the implementation under test is
//! reached only over the link, so a test system outside wz links it as wz's own tests do.
//!
//! # Opening a link
//!
//! [`adapter::LiveAdapter`] holds the system ports of one test case's run. A test link is added
//! with the end the lower tester component takes ([`adapter::LinkEnd`]): it accepts the
//! implementation's dial on a listener, or dials the implementation at the run's first send on
//! the link. [`adapter::LiveAdapter::pixit_link`] places the end where the test environment's
//! PIXIT says ([`pixit::TestLinkPixit`]): the listener at `X-LT-LOCATORS`, the dial to
//! `X-IUT-LOCATORS` from an optional source address. The channel of the test management protocol
//! is added over a connection the test system made ([`adapter::LiveAdapter::tmp`]).
//!
//! # Splitting a write
//!
//! A `split-next-write` on the link's adapter control port makes the next send on the link leave
//! as two writes, cut after the octets it names and the gap it names apart
//! ([`stream_link::Split`]). The adapter reads the split from the control port's value through
//! [`adapter::AdapterControl::split_of`]; the values are the records the suite's SCE units of
//! `conformance/suite/ac/` declare, and those documents are what the messages mean.
//!
//! # Observing the close
//!
//! When the implementation ends the link, by the end of its stream or by a reset
//! ([`stream_link::Closed`]), the run receives a `link-closed` on the link's adapter control
//! port, made by [`adapter::AdapterControl::link_closed`], at the instant the end was read. A
//! send on a link that ended, and anything else the adapter cannot carry out, is written to its
//! faults ([`adapter::LiveAdapter::faults`]) and is no message of any port.
//!
//! # Giving a clock
//!
//! An adapter is made on a [`clock::Clock`]: the time since the run's logical 0, which times
//! each arrival and answers the run when nothing arrived. [`clock::WallClock`] is the host's; a
//! test system that keeps a timeline of its own gives that one.
//!
//! # Tapping the links
//!
//! An adapter made with [`adapter::LiveAdapter::with_tap`] tells its [`tap::Tap`] of every read
//! and write on each link and channel as the socket made it, on the run's clock, with the link's
//! port, its ends and the implementation's interface as the PIXIT names it
//! (`X-TEST-LINK-INTERFACE`).
//!
//! # Multicast
//!
//! The lower tester makes no multicast link yet. The interface such a link sends on and joins its
//! group on is read as an index or an address ([`pixit::InterfaceRef`]), the form every host's
//! sockets take.

pub mod adapter;
pub mod clock;
pub mod pixit;
pub mod stream_link;
pub mod tap;
