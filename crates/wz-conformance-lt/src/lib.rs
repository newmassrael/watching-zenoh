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
//! - [`group_link`]: a link that is a multicast group, a whole message in each datagram.
//! - [`clock`]: the run's logical clock, and the clock a live run is timed by.
//! - [`adapter`]: the system adapter of a live run over the test links, the channel of the test
//!   management protocol and the adapter control ports.
//! - [`pixit`]: where one test environment places a test link.
//! - [`tap`]: the octets of the links as they cross, told to a tap beside the run, and where a
//!   message is among them.
//! - [`fault`]: what the adapter could not carry out, as values.
//! - [`cancel`]: the cancel of a run, which wakes whatever the run waits on.
//!
//! It is built on `std`, the SCE Rust runtime's `test` module, and `socket2` for a dial from a
//! chosen source address, and on nothing of any implementation: the implementation under test is
//! reached only over the link, so a test system outside wz links it as wz's own tests do.
//!
//! # Opening a link
//!
//! [`adapter::LiveAdapter`] holds the system ports of one test case's run. A test link is added
//! with the end the lower tester component takes ([`adapter::LinkEnd`]): it accepts the
//! implementation's dial on a listener, dials the implementation at the run's first send on
//! the link, or is a member of a multicast group from the moment the link is added.
//! [`adapter::LiveAdapter::pixit_link`] places the end where the test environment's PIXIT says
//! ([`pixit::TestLinkPixit`]): the listener at `X-LT-LOCATORS`, the dial to `X-IUT-LOCATORS` from
//! an optional source address, the group of `X-GROUP-LOCATOR` on the interface
//! `X-LT-GROUP-INTERFACE`. The channel of the test management protocol is dialled where the upper
//! tester listens ([`adapter::LiveAdapter::dial_tmp`]), or added over a connection the test system
//! made ([`adapter::LiveAdapter::tmp`]).
//!
//! A dial is given its time on the run's clock ([`adapter::Environment::dial_within`]). A link or
//! channel that cannot be made is a value that says which it is and why ([`fault::Unopened`]):
//! returned where the adapter is asked for it, and the failure the adapter answers the run with
//! where the run finds it.
//!
//! # Splitting a write
//!
//! A `split-next-write` on the link's adapter control port makes the next send on the link leave
//! as two writes, cut after the octets it names and the gap it names apart
//! ([`stream_link::Split`]). The adapter reads the split from the control port's value through
//! [`adapter::AdapterControl::asked_of`]; the values are the records the suite's SCE units of
//! `conformance/suite/ac/` declare, and those documents are what the messages mean.
//!
//! # Joining writes
//!
//! A `join-next-write` on the control port holds the next message sent on the link until as many as
//! it names were sent after it, and writes them all as one ([`stream_link::StreamLink::write_joined`]),
//! so an implementation finds in one read what a component says in several messages. Messages that
//! still wait as the run ends are a failure of the adapter's close.
//!
//! # Holding the reading
//!
//! A `hold-reads` on the control port holds the link's reading, or ends the hold
//! ([`stream_link::StreamLink::hold`]), so a component makes the implementation write to a link that
//! takes nothing more. On a link whose end is `accepts-narrow` ([`pixit::ComponentEnd`]) little is
//! written before that.
//!
//! # Ending the link
//!
//! A `close-link` on the control port ends the link from the lower tester's side with no message on
//! it, as a host does whose program is gone. The run is told of no close then, since the
//! implementation made none.
//!
//! # Observing the close
//!
//! When the implementation ends the link, by the end of its stream or by a reset
//! ([`stream_link::Closed`]), the run receives a `link-closed` on the link's adapter control
//! port, made by [`adapter::AdapterControl::link_closed`], at the instant the end was read. A
//! send on it after that was carried to an implementation that had left, which is no failure:
//! what it crossed as says so ([`tap::Crossed::unsent`]).
//!
//! # What the test system fails at
//!
//! What the adapter cannot carry out, what the host or a tap fails, and an upper tester that leaves
//! while the run goes on are the test system's failures, and no message of any port
//! ([`fault::Fault::failure`]). The adapter answers the run with the first of them, by its class
//! and in words, which ends the run with no verdict.
//!
//! # Cancelling a run
//!
//! The adapter's [`cancel::Cancel`] may be given from any thread. It ends what the adapter waits
//! on, whatever the run's clock says: the wait for an input, a dial, the gap of a split write,
//! and a read or a write of a link, whose socket it shuts down. A cancelled adapter answers each
//! question at once, that nothing arrived, and carries no send: whoever cancels stops the run too.
//!
//! # Giving a clock
//!
//! An adapter is made on a [`clock::Clock`], which times each arrival and says when an instant the
//! run waits for has come. The run's logical 0 is what it reads as the run starts the adapter
//! ([`clock::RunClock`]): what a stream brought before is an input at 0, and a datagram of before is
//! of no test case and dropped. [`clock::WallClock`] is the host's; a test system that keeps a
//! timeline of its own gives that one.
//!
//! # Tapping the links
//!
//! An adapter whose [`adapter::Environment`] has a tap tells the [`tap::Tap`] of every read
//! and write on each link and channel as the socket made it, on the run's clock, with the link's
//! port, its ends and the implementation's interface as the PIXIT names it
//! (`X-TEST-LINK-INTERFACE`). With a tap or without, the adapter keeps which of those reads or
//! writes each message crossed as ([`adapter::LiveAdapter::crossings`]). A tap that refuses
//! octets is a failure of the test system.
//!
//! # Multicast
//!
//! A link that is a multicast group ([`group_link::GroupLink`]) carries a batch in each datagram,
//! with no length before it. The interface it sends on and joins its group on is read as an index
//! or an address ([`pixit::InterfaceRef`]), the form every host's sockets take. It has no end the
//! implementation could give it and no split, and its tap names the two addresses of each datagram.

#[cfg(test)]
use wz_test_panics as _;

pub mod adapter;
pub mod cancel;
pub mod clock;
pub mod fault;
pub mod group_link;
pub mod pixit;
pub mod stream_link;
pub mod tap;
