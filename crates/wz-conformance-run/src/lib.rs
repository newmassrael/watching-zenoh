// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The executor of the zenoh conformance test suite, as a library a test system calls.
//!
//! A test system runs one test case at a time. It reads the list of them for an implementation's
//! PICS ([`cases`]), checks a case against one test environment's PIXIT before anything is opened
//! ([`prepare`]), and runs it ([`run`]) over the implementation or over the record of an earlier
//! run ([`Over`]). What it hands the run is its own: the clock, the place the log goes, the tap of
//! the octets, and the [`Cancel`] that ends the run from another thread. It starts and stops the
//! implementation and its upper tester itself. [`execute`] runs a test case whose machine the
//! caller brings. [`suite_revision`] names the suite the verdicts are of.
//!
//! # What a run ends with
//!
//! [`Outcome`] keeps apart what a verdict is about and what it is not:
//!
//! - [`Outcome::Judged`]: the test case ran to its verdict. The verdict `error` is one too: a
//!   codec that refused a message, or an error of the test case itself.
//! - [`Outcome::TestSystem`]: the test system failed, and nothing is said of the
//!   implementation: the upper tester was not reached or its channel ended, a test link could
//!   not be opened, the case sent on a link the implementation had not dialled, the tap refused
//!   octets, a link brought or the log was to hold more than [`MOST_LOG_OCTETS`], or a record is
//!   not one of this test case.
//! - [`Outcome::Cancelled`]: the test system cancelled the run.
//!
//! An implementation that closes the test link, or that a message no longer reaches, is no
//! failure of the test system: the test case judges it. Each outcome has the [`Record`] of what
//! crossed until then. A run replayed from the record of a judged run ends with its verdict.
//!
//! # The log
//!
//! The log is the test profile's `sce-test-log.v1`, one record at a time as a line of JSON, after
//! a first record that names the suite, the test case, the upper tester's address and the
//! reading of the caller's clock the run's instants count from. A record of a message a test link
//! or the upper tester's channel carried says beside the line which reads or writes of it, as a
//! tap counts them, held the message's octets ([`LogRecord::octets`]), and one of a message the
//! case sent and no link carried says why ([`LogRecord::unsent`]). The records are handed in
//! the order they were written, the first as the run begins and each of the others as the run
//! writes it; one of a message the case sends is handed once the send has returned. The log of a
//! run that is stopped, because it was cancelled or its test system failed, ends there. What
//! failed may be known only once the test case has ended, as of a record that is not the run's, so
//! a verdict in the log is the run's only where the [`Outcome`] is [`Outcome::Judged`].
//!
//! # Threads
//!
//! [`run`] and [`execute`] hold the thread that called them until the run ends, and hand the log on
//! it. The test case runs on a thread of its own, which has ended when they return. A [`Cancel`]
//! is cancelled from any thread, and from the log. [`Prepared`] may be sent to another thread and
//! shared. The tap and the clock are called from the threads of the run and of its links. Two
//! runs may be executed at once when they share no address and no upper tester: the crate keeps
//! no state of its own but the documents of the suite, read once.

#[cfg(test)]
use wz_test_panics as _;

mod catalog;
mod execute;
mod follow;
mod interpreted;
mod log;
mod record;

pub use catalog::{
    cases, prepare, CaseEntry, LinkEntry, Pics, Pixit, PlacedLink, Prepared, Refused, Selected,
    Unmet,
};
pub use execute::{execute, run, At, Channel, Executable, Outcome, Over, TestLink};
pub use log::{LogRecord, MOST_LOG_OCTETS};
pub use record::Record;
pub use sce_rust_runtime::test::Verdict;
pub use wz_conformance_lt::adapter::AdapterControl;
pub use wz_conformance_lt::cancel::Cancel;
pub use wz_conformance_lt::clock::{Clock, WallClock};
pub use wz_conformance_lt::pixit::{ComponentEnd, TestLinkPixit};
pub use wz_conformance_lt::stream_link::Closed;
pub use wz_conformance_lt::tap::{Carrier, Direction, Tap, TapSpan, TappedLink};
pub use wz_conformance_suite::structure::{End, FailSays};
pub use wz_conformance_suite::{suite_revision, PicsAnswer};
