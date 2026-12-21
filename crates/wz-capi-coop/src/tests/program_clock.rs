// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session on a clock the program sets, as the pico ABI's time base is: every timer of the
//! engine reads the clock it was opened with, so a lease runs on the program's time alone. The
//! router stand-in hangs (it reads and sends nothing and keeps its end), so nothing but the
//! session's lease can end the session.
//!
//! The session runs in the simulated world (`tests::sim`), whose one clock is the program's: it
//! moves only when the test moves it, and a read's wait takes none of it. What a test here holds
//! is that the lease is read against that clock, and that no read and no wait counts as time;
//! that the engine names no clock of the host is held by its build without `std`, which has none
//! to name. How often one read reads that clock and takes the session is counted here too, where
//! no input timed by the host cuts a read's wait short.

use std::sync::atomic::Ordering;

use wz_capi_port::{PeerLists, SessionDrive};

use super::sim::{each_seed, Sim, SimEngine};
use super::{CatchAll, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// The seed every test here runs on: the session's and the stand-in's entropy.
const SEED: u64 = 0x5eed_c10c;

/// The session's lease, in milliseconds.
const LEASE_MS: u64 = 500;

/// The reads made with the program's clock standing still: at the config's wait of 100 ms each,
/// a dozen leases of a clock that ran.
const STILL_READS: usize = 64;

/// How far the program's clock moves after each read once it has passed the lease: past the
/// bound of the close that follows the expiry within a few reads.
const STEP_MS: u64 = 50;

/// The most reads a test makes waiting for the session to end: a bound against a lease that
/// never runs out, which no expiry a test waits for comes near.
const MOST_READS: usize = 1_000;

/// A session of [`LEASE_MS`] dialled to a stand-in that hangs from the open on; it redials none,
/// so it ends with its link.
fn hung(sim: &Sim) -> (super::sim::StandIn, EngineHold<SimEngine>) {
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config().with(|config| CoopConfig {
        lease_ms: LEASE_MS,
        ..config
    }));
    router.freeze();
    (router, engine)
}

/// Read `engine` until it ends, the program's clock moved on by [`STEP_MS`] after each read:
/// how many reads that took.
fn reads_until_closed(sim: &Sim, engine: &SimEngine, what: &str) -> usize {
    let mut reads = 0;
    while !SessionDrive::is_closed(engine) {
        assert!(reads < MOST_READS, "{what}");
        let _ = SessionDrive::read(engine, false);
        sim.advance_ms(STEP_MS);
        reads += 1;
    }
    reads
}

/// Reads with the program's clock standing still, as many as a dozen leases of a clock that ran
/// would take, and the silent stand-in is still the session's peer; then the program's clock
/// passes the lease and runs on, and the stand-in is expired and the session ends.
#[test]
fn a_lease_on_the_programs_clock_runs_on_that_clock_alone() {
    let sim = Sim::new(SEED);
    let (_router, engine) = hung(&sim);

    for _ in 0..STILL_READS {
        SessionDrive::read(&*engine, false)
            .expect("the session stays open while the program's clock stands still");
    }
    assert_eq!(engine.peer_identities(), vec![(vec![ROUTER_ZID; 4], 0)]);

    sim.advance_ms(LEASE_MS + 100);
    reads_until_closed(
        &sim,
        &engine,
        "the session outlived its lease once the program's clock passed it",
    );
}

/// The CONTROL: the same hanging stand-in and lease, on the program's clock running from the
/// open on. The session ends once the clock has passed its lease and not before, so the reads see
/// an expiry when there is one, and the first test's session standing is the still clock's doing.
#[test]
fn a_lease_on_a_running_clock_runs_out_with_that_clock() {
    let sim = Sim::new(SEED);
    let (_router, engine) = hung(&sim);
    let reads = reads_until_closed(
        &sim,
        &engine,
        "a hanging stand-in was not expired by the running clock",
    );
    assert!(
        reads as u64 * STEP_MS >= LEASE_MS,
        "the session ended after {reads} reads of {STEP_MS} ms, inside its {LEASE_MS} ms lease"
    );
}

/// A read step on a session with nothing due reads the session's clock once, before its tasks ran,
/// and wakes their timers, moves every face, sweeps the gets and looks for a due job by that one
/// reading, none for its tasks apart from it. The read steps its one link itself and keeps that
/// link's deadlines (its keep-alive, its lease) with the session's: its wait has that deadline to
/// work out, and reads the clock once for it, a reading the step after the wait cannot use, as time
/// passes while the read waits. The session's lock is taken twice: for the wait and for the step. The counts are otherwise the same in every build,
/// one with groups among them, the session having joined none: the sweep of the gets, each face
/// and the look for a due job share the step's reading and its take. Where a read steps a face with
/// no look (a build that takes faces), the wait and the step each read the clock with nothing of the
/// session held (`SessionDue::now_us`), and the read keeps the wait's buffer for the next read and
/// takes the session once. The one-lock form (`wz_one_lock`) takes the
/// session as the face-lock form does: its links' due words and its own due are the target's
/// atomic word, which its wait reads with nothing held. Turned red by a step that
/// reads the clock again for its link, a wait that reads it with nothing to bound, an open that
/// wakes the reader for a scouting group the session does not answer on
/// (`Session::begin_answering`), whose wake the read serves the session's entry for, or a
/// read that takes the session for the groups of a session that joined none (a pass over them
/// beside the walk of `Session::pump`, whose groups' rows move their groups in their own
/// turns). Run under each seed of `SEEDS`: the stand-in sends nothing once the session rests,
/// so the read's wait is bounded by the link's deadlines alone and no input cuts it short.
#[test]
fn a_read_step_reads_the_clock_once_and_takes_the_session_for_its_wait_and_its_step() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        sim.reads_until(&engine, "the declarations to be told", || {
            engine.declarations_synced()
        });
        sim.rest(&engine);
        router.freeze();
        let (reads, takes) = (
            engine.clock_reads(),
            engine.takes.core.load(Ordering::SeqCst),
        );
        let _ = SessionDrive::read(&*engine, false);
        assert_eq!(
            engine.clock_reads() - reads,
            2,
            "one reading for the step, and one for a wait bounded by the link's own deadlines"
        );
        // A read whose pass stepped its face with no look keeps the buffer of waits for the next
        // read where the session has one reader, and takes the session for nothing else.
        let step_takes = usize::from(!cfg!(any(feature = "listen", feature = "group")));
        assert_eq!(
            engine.takes.core.load(Ordering::SeqCst) - takes,
            1 + step_takes,
            "one take for the wait, and one for the step's look where it makes one"
        );
    });
}
