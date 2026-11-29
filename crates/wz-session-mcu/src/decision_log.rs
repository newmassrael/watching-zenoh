// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The decision record of a fixed-memory node (decisions D16 and D24 of
//! `docs/session-lifecycle-intent.md`): the latest decisions of its reference monitor, each with its
//! subject, verb, object, channel and reason and its sequence number, kept in rows of fixed size,
//! and the count of every decision made.
//!
//! The record is a stream and the ring is its cache: the oldest row is written over when the ring
//! is full, and each row keeps the number it was made under, so a reader knows which decisions it
//! did not see (Common Criteria FAU_STG.4). How many rows a node keeps is a build parameter,
//! [`DECISION_ROWS`]. A reader says a row in the words of `lifecycle_wire::DecisionLine`.

use core::cell::RefCell;
use wz_runtime_coop::cs::Mutex;
use wz_session_core::lifecycle_monitor::{Decided, Decision, DecisionRecord, Request};

/// The rows a node's record keeps: `CONFIG_WZ_DECISION_ROWS`, which the Zephyr build hands to
/// cargo as `WZ_DECISION_ROWS`, or 4 when the build states none. A value that is not a decimal
/// number does not compile.
pub const DECISION_ROWS: usize = rows_stated(option_env!("WZ_DECISION_ROWS"), 4);

/// The rows `stated` names, the text of the build's `WZ_DECISION_ROWS`, or `default`.
const fn rows_stated(stated: Option<&str>, default: usize) -> usize {
    let Some(text) = stated else {
        return default;
    };
    let mut rest = text.as_bytes();
    assert!(!rest.is_empty(), "WZ_DECISION_ROWS is empty");
    let mut rows = 0usize;
    while let [digit, tail @ ..] = rest {
        assert!(
            digit.is_ascii_digit(),
            "WZ_DECISION_ROWS is not a decimal number"
        );
        let next = match rows.checked_mul(10) {
            Some(tens) => tens.checked_add(digit.saturating_sub(b'0') as usize),
            None => None,
        };
        assert!(next.is_some(), "WZ_DECISION_ROWS is past the address space");
        rows = match next {
            Some(next) => next,
            None => 0,
        };
        rest = tail;
    }
    rows
}

/// The latest `N` decisions of a node's monitor, and how many it made.
///
/// A critical section guards it, as the crate's other shared state is (`PeerStore`), so a node
/// declares it in a `static` beside the node it records for.
pub struct DecisionLog<const N: usize> {
    ring: Mutex<RefCell<Ring<N>>>,
}

/// The rows, the next one to write, and the count of decisions made.
struct Ring<const N: usize> {
    rows: [Option<Row>; N],
    next: usize,
    made: u32,
}

/// One decision kept, with the number it was made under.
#[derive(Clone, Copy)]
struct Row {
    made: u32,
    decided: Decided,
}

impl<const N: usize> DecisionLog<N> {
    /// A record of no decision. `const`, so a `static` can be one.
    pub const fn new() -> Self {
        Self {
            ring: Mutex::new(RefCell::new(Ring {
                rows: [None; N],
                next: 0,
                made: 0,
            })),
        }
    }

    /// Call `each` with every decision kept and the number it was made under, the oldest first.
    pub fn each(&self, mut each: impl FnMut(u32, &Decided)) {
        wz_runtime_coop::cs::with(|cs| {
            let ring = self.ring.borrow_ref(cs);
            let older = ring.rows.get(ring.next..).unwrap_or_default();
            let newer = ring.rows.get(..ring.next).unwrap_or_default();
            for row in older.iter().chain(newer).flatten() {
                each(row.made, &row.decided);
            }
        });
    }

    /// How many decisions were made, kept or written over since: the number the latest was made
    /// under. It wraps as the counter of a stream does, so a reader takes differences.
    pub fn made(&self) -> u32 {
        wz_runtime_coop::cs::with(|cs| self.ring.borrow_ref(cs).made)
    }
}

impl<const N: usize> Default for DecisionLog<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> DecisionRecord for DecisionLog<N> {
    fn record(&self, request: &Request<'_>, decision: Decision) {
        let decided = Decided::of(request, decision);
        wz_runtime_coop::cs::with(|cs| {
            let mut ring = self.ring.borrow_ref_mut(cs);
            let made = ring.made.wrapping_add(1);
            ring.made = made;
            let at = ring.next;
            if let Some(slot) = ring.rows.get_mut(at) {
                *slot = Some(Row { made, decided });
            }
            let after = at.wrapping_add(1);
            ring.next = if after >= N { 0 } else { after };
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;
    use wz_session_core::lifecycle_monitor::{Channel, Grounds, Object, Refusal, Subject};
    use wz_session_core::lifecycle_node::{Commander, Verb};

    fn request(verb: Verb) -> Request<'static> {
        Request {
            subject: Commander::Unproven,
            verb,
            object: Object {
                peer: "1f",
                generation: None,
                key: None,
                digest: None,
            },
            channel: Channel::Pipe,
        }
    }

    /// Every decision is counted and the latest are kept, the oldest first, each with the number it
    /// was made under; past the rows the oldest is written over. Red if `record` skipped a
    /// decision, kept the wrong end or numbered a row by the count at the time it is read.
    #[test]
    fn the_record_keeps_the_latest_decisions_and_counts_every_one() {
        let log: DecisionLog<2> = DecisionLog::new();
        let verbs = [Verb::Open, Verb::Close, Verb::Reset];
        for verb in verbs {
            log.record(&request(verb), Decision::Deny(Refusal::Unproven));
        }
        let mut kept = Vec::new();
        log.each(|made, row| kept.push((made, row.verb, row.subject, row.decision)));
        assert_eq!(
            kept,
            [
                (
                    2,
                    Verb::Close,
                    Subject::Unproven,
                    Decision::Deny(Refusal::Unproven)
                ),
                (
                    3,
                    Verb::Reset,
                    Subject::Unproven,
                    Decision::Deny(Refusal::Unproven)
                ),
            ]
        );
        assert_eq!(log.made(), 3);
        log.record(&request(Verb::Status), Decision::Permit(Grounds::PipeOwner));
        let mut last = None;
        log.each(|made, row| last = Some((made, row.decision)));
        assert_eq!(last, Some((4, Decision::Permit(Grounds::PipeOwner))));
        assert_eq!(log.made(), 4);
    }

    /// A record with no rows still counts.
    #[test]
    fn a_record_of_no_rows_counts_every_decision() {
        let log: DecisionLog<0> = DecisionLog::new();
        log.record(&request(Verb::Open), Decision::Deny(Refusal::NotBound));
        let mut rows = 0;
        log.each(|_, _| rows += 1);
        assert_eq!((rows, log.made()), (0, 1));
    }

    /// The rows a build states are the rows it keeps, and a build that states none keeps four.
    /// Red if the default moved or a stated number were read as another.
    #[test]
    fn the_rows_are_what_the_build_states_or_four() {
        assert_eq!(rows_stated(None, 4), 4);
        assert_eq!(rows_stated(Some("0"), 4), 0);
        assert_eq!(rows_stated(Some("16"), 4), 16);
        assert_eq!(
            DECISION_ROWS,
            rows_stated(option_env!("WZ_DECISION_ROWS"), 4)
        );
    }

    /// A stated value that is not a decimal number is refused, never read as the default: in a
    /// build it does not compile, since the constant is evaluated when the crate is.
    #[test]
    #[should_panic(expected = "WZ_DECISION_ROWS is not a decimal number")]
    fn a_stated_value_that_is_no_number_is_refused() {
        let _ = rows_stated(Some("4x"), 4);
    }
}
