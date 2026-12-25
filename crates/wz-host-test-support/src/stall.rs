// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one place a test whose subject is the host reads the wall clock, sleeps or waits
//! (`docs/design/flake-zero.md`, section 5.4; the gate `host_test_rule_gate` refuses every other).
//!
//! [`until`] returns what came, and has no bound: a caller is handed no time to judge and no answer
//! a loaded host could change, and none is made here. While it waits it says what for and where, so
//! a run whose event never comes ends by whoever runs it, with no verdict and that line as its last
//! word. So the event is one the code under test says (a count it keeps, a message it sends, a
//! child's end), and a look at one that another thread or process owes fails where that one ended
//! without it, or the wait outlives the one it waits for.
//!
//! [`lasted_at_least`] is for the one time a loaded host cannot change: a wait that is itself the
//! subject, a sleep or a park, ends no sooner than it asked. It runs the wait once, hands back no
//! time, and has no upper end, as every wait may last longer than it asked.

use std::fmt::Display;
use std::io::Write;
use std::panic::Location;
use std::time::{Duration, Instant};

/// How often a wait says what it is for: words for whoever reads the log, never a verdict.
const SAID_EVERY: Duration = Duration::from_secs(10);

/// What one look finds: whether the event came, or what it brought.
pub trait Look {
    /// What the event brings the test.
    type Came;

    /// What came, or None while nothing has.
    fn came(self) -> Option<Self::Came>;
}

impl Look for bool {
    type Came = ();

    fn came(self) -> Option<()> {
        // Built only where the event came: a unit, so nothing is dropped where it did not.
        self.then_some(())
    }
}

impl<T> Look for Option<T> {
    type Came = T;

    fn came(self) -> Option<T> {
        self
    }
}

/// Look until the event `what` names came, and return what it brought:
/// `until("the read's end", || read.is_finished())`, `until("the answer", || rx.try_recv().ok())`,
/// `until("the child's exit", || child.try_wait().unwrap())`. It ends with the event alone; every
/// [`SAID_EVERY`] it writes `what`, the caller's place and the test's name to the standard error.
/// `what` is written only then, so it can carry the state of the run.
#[track_caller]
pub fn until<L: Look>(what: impl Display, look: impl FnMut() -> L) -> L::Came {
    until_saying(SAID_EVERY, what, look, |line| {
        // The handle and no `eprintln!`: the harness keeps what the macros print until the test ends,
        // which one that hangs never does. A log that is gone is no reason to end the wait.
        let _ = writeln!(std::io::stderr(), "{line}");
    })
}

/// Run `wait` once and fail where it ended sooner than `least` after it began. How much longer it
/// lasted is no part of the answer: the lengths a wait hands to the system are judged as numbers,
/// where they are made.
#[track_caller]
pub fn lasted_at_least(what: impl Display, least: Duration, wait: impl FnOnce()) {
    let began = Instant::now();
    wait();
    let lasted = began.elapsed();
    assert!(
        lasted >= least,
        "{what} ended after {lasted:?}, sooner than {least:?}"
    );
}

#[track_caller]
fn until_saying<L: Look>(
    every: Duration,
    what: impl Display,
    mut look: impl FnMut() -> L,
    mut say: impl FnMut(String),
) -> L::Came {
    let at = Location::caller();
    let began = Instant::now();
    let mut said = Duration::ZERO;
    loop {
        if let Some(came) = look().came() {
            return came;
        }
        let waited = began.elapsed();
        if waited.saturating_sub(said) >= every {
            said = waited;
            let thread = std::thread::current();
            say(format!(
                "WAITING: {what}, at {at} in {}, {} s so far",
                thread.name().unwrap_or("a thread with no name"),
                waited.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn until_returns_what_the_event_brought_after_as_many_looks_as_it_took() {
        let mut looks = 0;
        let came = until("the third look", || {
            looks += 1;
            (looks == 3).then_some(looks)
        });
        assert_eq!((came, looks), (3, 3));
        until("a fact", || true);
    }

    /// Each look that finds nothing past the interval says the event and the caller's place, and the
    /// wait goes on to the event. Turned red by a wait that ends at its interval, or says the place
    /// of the guard in place of its caller's.
    #[test]
    fn until_says_what_it_waits_for_and_where_and_goes_on() {
        let (mut looks, mut said) = (0, Vec::new());
        let line = line!() + 1;
        let came = until_saying(
            Duration::ZERO,
            "the third look",
            || {
                looks += 1;
                (looks == 3).then_some(looks)
            },
            |line| said.push(line),
        );
        assert_eq!((came, said.len()), (3, 2));
        let start = format!("WAITING: the third look, at {}:{line}:", file!());
        assert!(said.iter().all(|one| one.starts_with(&start)), "{said:?}");
    }

    /// A wait is run once, and one that ended sooner than it had to is refused. The two leasts are
    /// ones no host's speed comes to: none at all, and more time than there is.
    #[test]
    fn lasted_at_least_runs_the_wait_once_and_refuses_one_that_ended_sooner() {
        let mut runs = 0;
        lasted_at_least("a wait of any length", Duration::ZERO, || runs += 1);
        assert_eq!(runs, 1);
        let sooner = std::panic::catch_unwind(|| lasted_at_least("a wait", Duration::MAX, || ()));
        let said = sooner.expect_err("it ended sooner than that");
        let said = said.downcast_ref::<String>().expect("a formatted message");
        assert!(said.starts_with("a wait ended after"), "{said}");
    }

    /// A wait that has not lasted its interval says nothing. Turned red by one that writes at every
    /// look.
    #[test]
    fn until_says_nothing_before_its_interval() {
        let (mut looks, mut said) = (0, 0);
        until_saying(
            Duration::MAX,
            "the third look",
            || {
                looks += 1;
                looks == 3
            },
            |_| said += 1,
        );
        assert_eq!((looks, said), (3, 0));
    }
}
