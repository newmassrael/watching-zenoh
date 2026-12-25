// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The publishers of a session gated on each link by their history: the sending end of
//! [`super::LinkGates`]. A gated publisher sends none of its puts on a link that came up until the
//! history queryable it names has answered a query that came over it, or the publisher's wait has
//! passed since the link came up.
//!
//! The gates lie in a table of their own beside the write filters' ([`PublisherGates`]), one row
//! for each gated publisher, named by its filter's handle: a filter's row and the plan its bare
//! puts are sent from are the same with a gate as without one. A row keeps the gates of the links
//! still closed alone, since a link no gate names and an open one are sent to alike, so its table
//! is as wide as the links that come up within one wait. A put reads its publisher's row once, as
//! it is decided ([`GatedBy`]), and every face it walks after by that reading.
//!
//! A link that comes up closes its own gate in every row and no other: a second link to a node the
//! session reaches already takes nothing until its history is in, and the first, which that node
//! has read its history over, takes each put all the while. Stopping the first too would lose what
//! it carries to a subscriber that asks no history again, a stock one among them, for nothing the
//! order of the second needs. A callback of a row's history
//! queryable for a query that came over a link whose gate is closed closes it anew for as long as
//! the callback runs, so the deadline cannot open it while the answer is written and a put the
//! callback makes is kept off the link, and opens it as the callback returns. A link that goes
//! down lets go of its gates. Which queryable a callback runs for and which link a query came over
//! are the driver's to say, which numbers the links.

use core::num::NonZeroU32;

use super::{key_of_link, Admission, GateKey, GateTicket, LinkGates};
use crate::dues::deadline_after;
use crate::session_tables::WriteFilterHandle;
use crate::wire_id::EntityId;

/// The milliseconds of the session's clock reading `now_us`, the time a gate is kept in.
fn ms(now_us: u64) -> u64 {
    now_us / 1_000
}

/// One gated publisher: its filter, the history queryable that opens its gates, the wait that
/// opens them without it, and the gates of the links still closed.
struct Gated<const LINKS: usize> {
    filter: WriteFilterHandle,
    /// `None` once the queryable was undeclared: the wait alone opens the gates from then on.
    cache: Option<EntityId>,
    wait_ms: NonZeroU32,
    gates: LinkGates<LINKS>,
}

/// Why a publisher was not gated ([`PublisherGates::gate`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateRefused {
    /// The filter is gated already, or the queryable opens another publisher's gates.
    Named,
    /// Every row names another publisher.
    Full,
}

/// The gated publishers of a session, `PUBLISHERS` at most, each with the gates of `LINKS` links
/// closed at once. A link that comes up while every gate of a publisher is closed is not gated.
pub struct PublisherGates<const PUBLISHERS: usize, const LINKS: usize> {
    rows: [Option<Gated<LINKS>>; PUBLISHERS],
}

impl<const PUBLISHERS: usize, const LINKS: usize> Default for PublisherGates<PUBLISHERS, LINKS> {
    fn default() -> Self {
        Self::new()
    }
}

/// What a put reads of its publisher's gates as it is decided: the publisher and the time, so
/// every face the put walks is judged at that one time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GatedBy {
    filter: WriteFilterHandle,
    now_ms: u64,
}

/// A callback of a history queryable under way for a query of a link whose gate it closed anew
/// ([`PublisherGates::history_began`]): what opens that gate as the callback returns.
#[derive(Clone, Copy, Debug)]
pub struct HistoryHold {
    filter: WriteFilterHandle,
    key: GateKey,
    ticket: GateTicket,
}

impl<const PUBLISHERS: usize, const LINKS: usize> PublisherGates<PUBLISHERS, LINKS> {
    /// No publisher gated.
    pub const fn new() -> Self {
        Self {
            rows: [const { None }; PUBLISHERS],
        }
    }

    fn row(&self, filter: WriteFilterHandle) -> Option<&Gated<LINKS>> {
        self.rows.iter().flatten().find(|row| row.filter == filter)
    }

    fn row_mut(&mut self, filter: WriteFilterHandle) -> Option<&mut Gated<LINKS>> {
        self.rows
            .iter_mut()
            .flatten()
            .find(|row| row.filter == filter)
    }

    /// Gate the publisher of `filter` by the history queryable `cache`, the links that stand
    /// left open.
    pub fn gate(
        &mut self,
        filter: WriteFilterHandle,
        cache: EntityId,
        wait_ms: NonZeroU32,
    ) -> Result<(), GateRefused> {
        let named = self
            .rows
            .iter()
            .flatten()
            .any(|row| row.filter == filter || row.cache == Some(cache));
        if named {
            return Err(GateRefused::Named);
        }
        let free = self
            .rows
            .iter_mut()
            .find(|row| row.is_none())
            .ok_or(GateRefused::Full)?;
        *free = Some(Gated {
            filter,
            cache: Some(cache),
            wait_ms,
            gates: LinkGates::new(),
        });
        Ok(())
    }

    /// What a put of `filter`'s entity reads of its gates, at the time `now_us` reads: `None`
    /// for a publisher no row gates, with no clock read.
    pub fn gated_by(
        &self,
        filter: Option<WriteFilterHandle>,
        now_us: impl FnOnce() -> u64,
    ) -> Option<GatedBy> {
        let filter = filter?;
        self.row(filter)?;
        Some(GatedBy {
            filter,
            now_ms: ms(now_us()),
        })
    }

    /// Whether a put that read `gate` goes on a face whose link is `link`: always for a put no
    /// gate holds, a publisher no row gates any more, and a face with no link named; never on a
    /// link whose gate was closed when the put was decided.
    pub fn passes(&self, gate: Option<GatedBy>, link: Option<u64>) -> bool {
        let (Some(gate), Some(link)) = (gate, link) else {
            return true;
        };
        self.row(gate.filter).is_none_or(|row| {
            row.gates.admission(&key_of_link(link), gate.now_ms) != Admission::Closed
        })
    }

    /// The link `link` came up at `now_us`: every publisher's gate of it closes until the
    /// publisher's wait has passed. A row that holds no place for it leaves the link open.
    pub fn link_up(&mut self, link: u64, now_us: u64) {
        let (key, now_ms) = (key_of_link(link), ms(now_us));
        for row in self.rows.iter_mut().flatten() {
            row.gates.retain_closed(now_ms);
            let until = deadline_after(now_ms, u64::from(row.wait_ms.get()));
            let _ = row.gates.close(key, until);
        }
    }

    /// The link `link` went: no gate names it.
    pub fn link_down(&mut self, link: u64) {
        let key = key_of_link(link);
        for row in self.rows.iter_mut().flatten() {
            row.gates.forget(&key);
        }
    }

    /// A callback of the queryable `cache` begins at `now_us` for a query that came over the
    /// link `link`: where it is a gated publisher's history and that link's gate is closed, the gate
    /// is closed anew until the publisher's wait has passed from now, and what opens it is
    /// answered. `None` for any other queryable and any other link.
    pub fn history_began(
        &mut self,
        cache: EntityId,
        link: u64,
        now_us: u64,
    ) -> Option<HistoryHold> {
        let row = self
            .rows
            .iter_mut()
            .flatten()
            .find(|row| row.cache == Some(cache))?;
        let (key, now_ms) = (key_of_link(link), ms(now_us));
        if row.gates.admission(&key, now_ms) != Admission::Closed {
            return None;
        }
        let until = deadline_after(now_ms, u64::from(row.wait_ms.get()));
        let ticket = row.gates.close(key, until).ok()?;
        Some(HistoryHold {
            filter: row.filter,
            key,
            ticket,
        })
    }

    /// The callback `hold` was taken for returned: its link's gate opens, unless the link went
    /// since, and its row is let go of. Whether it opened.
    pub fn history_returned(&mut self, hold: HistoryHold) -> bool {
        let Some(row) = self.row_mut(hold.filter) else {
            return false;
        };
        let opened = row.gates.open(hold.ticket);
        if opened {
            row.gates.forget(&hold.key);
        }
        opened
    }

    /// The write filter `filter` went: its publisher is gated no more.
    pub fn filter_gone(&mut self, filter: WriteFilterHandle) {
        for row in &mut self.rows {
            if row.as_ref().is_some_and(|row| row.filter == filter) {
                *row = None;
            }
        }
    }

    /// The queryable `cache` went: the gates it opened open by the wait alone from now on.
    pub fn cache_gone(&mut self, cache: EntityId) {
        for row in self.rows.iter_mut().flatten() {
            if row.cache == Some(cache) {
                row.cache = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: NonZeroU32 = match NonZeroU32::new(50) {
        Some(wait) => wait,
        None => panic!("a wait"),
    };

    /// The table the cases below gate by.
    const PUBLISHERS: usize = 4;
    type Gates = super::PublisherGates<PUBLISHERS, 8>;

    fn filter(n: u32) -> WriteFilterHandle {
        WriteFilterHandle::from_bits(NonZeroU32::new(n | (1 << 16)).expect("a word"))
            .expect("a handle")
    }

    /// What a put of filter 1 reads of `gates` at `us`.
    fn read(gates: &Gates, us: u64) -> Option<GatedBy> {
        gates.gated_by(Some(filter(1)), || us)
    }

    /// A publisher is gated once, by a queryable no other publisher names, and one past the table
    /// is refused. Turned red by `PublisherGates::gate` that takes a second row for a filter or a
    /// queryable already named.
    #[test]
    fn a_publisher_is_gated_once_and_the_table_is_bounded() {
        let mut gates = Gates::new();
        assert_eq!(gates.gate(filter(1), 10, WAIT), Ok(()));
        assert_eq!(gates.gate(filter(1), 11, WAIT), Err(GateRefused::Named));
        assert_eq!(gates.gate(filter(2), 10, WAIT), Err(GateRefused::Named));
        for n in 2..=PUBLISHERS as u32 {
            assert_eq!(gates.gate(filter(n), 10 + n, WAIT), Ok(()));
        }
        assert_eq!(gates.gate(filter(99), 99, WAIT), Err(GateRefused::Full));
        gates.filter_gone(filter(1));
        assert_eq!(gates.gate(filter(99), 99, WAIT), Ok(()), "a row let go of");
    }

    /// A link that comes up is closed to a gated publisher alone, until its deadline or until a
    /// callback of the history for that link returns; a link that stood before is open. Turned
    /// red by `PublisherGates::passes` that reads another publisher's row, or `link_up` that
    /// sets no deadline.
    #[test]
    fn a_link_that_comes_up_is_closed_to_the_gated_publisher_until_its_history_or_deadline() {
        let mut gates = Gates::new();
        gates.link_up(9, 0);
        gates.gate(filter(1), 10, WAIT).unwrap();
        let (a, b) = (1, 2);
        gates.link_up(a, 1_000_000);
        gates.link_up(b, 1_000_000);
        assert!(!gates.passes(read(&gates, 1_000_000), Some(a)));
        assert!(!gates.passes(read(&gates, 1_000_000), Some(b)));
        assert!(
            gates.passes(read(&gates, 1_000_000), Some(9)),
            "a link that stood"
        );
        assert!(
            gates.passes(read(&gates, 1_000_000), None),
            "a face with no link named"
        );
        assert_eq!(gates.gated_by(Some(filter(2)), || unreachable!()), None);
        assert!(gates.passes(None, Some(a)), "a put no gate holds");
        let hold = gates
            .history_began(10, a, 1_010_000)
            .expect("a's gate is closed");
        assert!(
            !gates.passes(read(&gates, 1_020_000), Some(a)),
            "held while the callback runs"
        );
        assert!(gates.history_returned(hold));
        assert!(
            gates.passes(read(&gates, 1_020_000), Some(a)),
            "opened by its history"
        );
        assert!(
            !gates.passes(read(&gates, 1_020_000), Some(b)),
            "the other link waits"
        );
        assert!(
            gates.passes(read(&gates, 1_051_000), Some(b)),
            "its deadline opens it"
        );
        assert!(
            gates.history_began(10, a, 1_030_000).is_none(),
            "an open gate is held by no callback"
        );
        assert!(
            gates.history_began(11, b, 1_030_000).is_none(),
            "another queryable"
        );
    }

    /// A link's gate is closed for the publisher's whole wait wherever in a millisecond the link came
    /// up, and wherever in one a callback of its history closed it anew. The CONTROL is the read a
    /// millisecond past the wait, which it lets by. Turned red by an `until` counted from the
    /// reading cut to its millisecond (`PublisherGates::link_up`, `PublisherGates::history_began`).
    #[test]
    fn a_gate_is_closed_for_its_whole_wait_wherever_in_a_millisecond_it_closed() {
        let wait_us = u64::from(WAIT.get()) * 1_000;
        for place_us in [0, 1, 500, 999] {
            let mut gates = Gates::new();
            gates.gate(filter(1), 10, WAIT).unwrap();
            let a = 1;
            let mut closed_us = 1_000_000 + place_us;
            gates.link_up(a, closed_us);
            for closing in ["the link's", "the callback's"] {
                let ends_us = closed_us + wait_us;
                assert!(
                    !gates.passes(read(&gates, ends_us - 1), Some(a)),
                    "{closing}, {place_us} us in: a microsecond short"
                );
                closed_us = ends_us - 1;
                if closing == "the link's" {
                    assert!(gates.history_began(10, a, closed_us).is_some());
                } else {
                    assert!(
                        gates.passes(read(&gates, ends_us + 1_000), Some(a)),
                        "CONTROL"
                    );
                }
            }
        }
    }

    /// A callback that runs past the deadline the link came up with keeps the gate closed, the
    /// gate a callback that began after it holds is not opened by it, and a link that went is
    /// opened by no callback. Turned red by `history_began` that keeps the first deadline, or
    /// `history_returned` that opens a gate closed again since.
    #[test]
    fn a_callback_holds_the_gate_past_the_first_deadline_and_opens_its_own_closing_alone() {
        let mut gates = Gates::new();
        gates.gate(filter(1), 10, WAIT).unwrap();
        let a = 1;
        gates.link_up(a, 0);
        let hold = gates.history_began(10, a, 40_000).expect("closed");
        assert!(
            !gates.passes(read(&gates, 60_000), Some(a)),
            "past the first deadline"
        );
        // A second query of the link, answered beside the first, closes it anew: the gate is the
        // later callback's to open.
        let later = gates.history_began(10, a, 70_000).expect("closed still");
        assert!(!gates.history_returned(hold));
        assert!(!gates.passes(read(&gates, 80_000), Some(a)));
        let hold = later;
        gates.link_down(a);
        assert!(!gates.history_returned(hold), "a link that went");
        assert!(
            gates.passes(read(&gates, 80_000), Some(a)),
            "no gate names it"
        );
    }

    /// A link that comes up while the history of another is being answered is closed, and the
    /// callback that returns opens its own link and leaves it closed; a link whose history was
    /// answered is closed by no other that comes up; and one that goes takes its own gate alone.
    /// Turned red by a `link_up`, a `history_returned` or a `link_down` that reaches the gate of
    /// another link.
    #[test]
    fn a_link_that_comes_up_or_goes_moves_no_gate_of_another() {
        let mut gates = Gates::new();
        gates.gate(filter(1), 10, WAIT).unwrap();
        let (a, b, c) = (1, 2, 3);
        let open =
            |gates: &Gates, us| [a, b, c].map(|link| gates.passes(read(gates, us), Some(link)));
        gates.link_up(a, 0);
        let hold = gates.history_began(10, a, 1_000).expect("closed");
        gates.link_up(b, 2_000);
        assert_eq!(open(&gates, 2_000), [false, false, true], "c is not up yet");
        assert!(gates.history_returned(hold));
        assert_eq!(
            open(&gates, 3_000),
            [true, false, true],
            "a's history alone is in"
        );
        gates.link_up(c, 4_000);
        assert_eq!(open(&gates, 4_000), [true, false, false], "a stays open");
        gates.link_down(b);
        assert_eq!(open(&gates, 4_000), [true, true, false], "b took its gate");
        let hold = gates.history_began(10, c, 5_000).expect("closed");
        assert!(gates.history_returned(hold));
        assert_eq!(open(&gates, 5_000), [true; 3]);
    }

    /// A queryable that goes leaves its publisher's gates to their deadlines, and a filter that
    /// goes leaves no gate. Turned red by `cache_gone` that frees the row, or `filter_gone` that
    /// keeps it.
    #[test]
    fn a_history_that_goes_leaves_the_deadline_and_a_filter_that_goes_leaves_nothing() {
        let mut gates = Gates::new();
        gates.gate(filter(1), 10, WAIT).unwrap();
        let a = 1;
        gates.link_up(a, 0);
        gates.cache_gone(10);
        assert!(gates.history_began(10, a, 1_000).is_none());
        assert!(!gates.passes(read(&gates, 1_000), Some(a)));
        assert!(gates.passes(read(&gates, 51_000), Some(a)));
        gates.link_up(a, 60_000);
        gates.filter_gone(filter(1));
        assert_eq!(gates.gated_by(Some(filter(1)), || unreachable!()), None);
    }
}
