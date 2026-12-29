// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What came of each endpoint of a session: how often it was tried, how many of its last tries came
//! to no link, and why the last of them did not ([`EndpointTries`]).
//!
//! A face's place keeps why the last endpoint its life tried came to no link
//! (`crate::face_table::FaceUp`), whichever endpoint that was and until the session ends with it.
//! A program that asks why one of its endpoints is no link asks of a row of its config, at any
//! time, so this is kept a row apart, by the number the row's links are named by
//! ([`LinkSlot`]). It is part of the session's state, so it takes nothing of the heap after the
//! open, and nothing is formatted into it.

use crate::link::{LinkCause, LinkCauseKind};
use crate::link_restriction::{LinkSlot, GROUP_SLOTS};
use crate::transport_refusal::EndpointAt;

/// What a session tells of one of its endpoints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EndpointFacts {
    /// How often the session tried it since its open, saturating.
    pub tries: u32,
    /// How many tries in a row came to no link, the last one among them: none while it is up.
    pub failed: u32,
    /// Why the last try that came to no link did not; unstated where none has.
    pub cause: LinkCause,
    /// Whether a link to it is up, or the port or the group stands.
    pub up: bool,
}

/// What a try of an endpoint came to, as the look that carried it out tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Came {
    /// It was begun.
    Tried,
    /// It came to no link, for this.
    Failed(LinkCause),
    /// Its link is up, its port listens or its group is joined.
    Up,
}

/// One endpoint's record: sixteen bytes, the kind held as its number so that zero is no try.
#[derive(Clone, Copy, Debug)]
struct Row {
    tries: u32,
    failed: u32,
    native: i32,
    kind: u8,
}

crate::zero_empty!(Row {
    tries,
    failed,
    native,
    kind,
});

impl Row {
    const NONE: Self = Self {
        tries: 0,
        failed: 0,
        native: 0,
        kind: 0,
    };
}

/// How many endpoints a session's links are numbered by: a row for each.
const ROWS: usize = GROUP_SLOTS.end as usize;

/// What came of the endpoints of a session, a row for each that its links are named by.
#[derive(Debug)]
pub struct EndpointTries {
    rows: [Row; ROWS],
}

crate::zero_empty!(EndpointTries { rows });

impl Default for EndpointTries {
    fn default() -> Self {
        Self::new()
    }
}

impl EndpointTries {
    /// The record of a session that tried none of its endpoints.
    pub const fn new() -> Self {
        Self {
            rows: [Row::NONE; ROWS],
        }
    }

    /// Note what a try of `endpoint` came to. An endpoint of no row of the config's, or of one past
    /// the rows the build numbers, is kept nowhere.
    // Out of line: told at a dial's begin and at its end, neither on a path a message takes.
    #[inline(never)]
    pub fn note(&mut self, endpoint: EndpointAt, came: Came) {
        let Some(row) = slot_of(endpoint).and_then(|slot| self.rows.get_mut(at(slot))) else {
            return;
        };
        match came {
            Came::Tried => row.tries = row.tries.saturating_add(1),
            Came::Failed(why) => {
                row.failed = row.failed.saturating_add(1);
                row.kind = why.kind.code();
                row.native = why.native;
            }
            // Why the last try failed stays: a program that reads it late still learns it.
            Came::Up => row.failed = 0,
        }
    }

    /// What came of the endpoint `slot` names, `up` being whether its link, its port or its group
    /// stands now, which the session reads off what it holds.
    pub fn read(&self, slot: LinkSlot, up: bool) -> EndpointFacts {
        let row = self.rows.get(at(slot)).copied().unwrap_or(Row::NONE);
        EndpointFacts {
            tries: row.tries,
            failed: if up { 0 } else { row.failed },
            cause: LinkCause::new(
                LinkCauseKind::from_code(row.kind).unwrap_or(LinkCauseKind::Other),
                row.native,
            ),
            up,
        }
    }
}

/// The row of the endpoint `slot` names.
fn at(slot: LinkSlot) -> usize {
    usize::from(slot.get())
}

/// The number the links of `endpoint` are named by; none for an endpoint of no row.
fn slot_of(endpoint: EndpointAt) -> Option<LinkSlot> {
    match endpoint {
        EndpointAt::Dial(row) => LinkSlot::dial(row),
        EndpointAt::Listen(row) => LinkSlot::listener(row),
        EndpointAt::Group(row) => LinkSlot::group(row),
        EndpointAt::Unnamed | EndpointAt::Named => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFUSED: LinkCause = LinkCause::new(LinkCauseKind::Refused, 111);

    /// Each endpoint answers for itself: its tries, those in a row that came to no link, and why the
    /// last did not, which stays once a link is up while the count goes. Turned red by a row two
    /// endpoints share, a count an up endpoint keeps, or a cause its link's coming up lets go of.
    #[test]
    fn each_endpoint_keeps_what_its_own_tries_came_to() {
        let mut tries = EndpointTries::new();
        let (dial, port) = (EndpointAt::Dial(0), EndpointAt::Listen(0));
        for _ in 0..2 {
            tries.note(dial, Came::Tried);
            tries.note(dial, Came::Failed(REFUSED));
        }
        tries.note(port, Came::Tried);
        let held = LinkCause::new(LinkCauseKind::NoSocket, 98);
        tries.note(port, Came::Failed(held));
        let slot = LinkSlot::dial(0).expect("a build dials one endpoint");
        let of_dial = EndpointFacts {
            tries: 2,
            failed: 2,
            cause: REFUSED,
            up: false,
        };
        assert_eq!(tries.read(slot, false), of_dial);
        if let Some(slot) = LinkSlot::listener(0) {
            assert_eq!(
                tries.read(slot, false),
                EndpointFacts {
                    tries: 1,
                    failed: 1,
                    cause: held,
                    up: false
                }
            );
        }
        tries.note(dial, Came::Tried);
        tries.note(dial, Came::Up);
        let up = EndpointFacts {
            tries: 3,
            failed: 0,
            cause: REFUSED,
            up: true,
        };
        assert_eq!(tries.read(slot, true), up);
        assert_eq!(
            tries.read(slot, false).failed,
            0,
            "lost, and not tried since"
        );
    }

    /// An endpoint of no row is noted in none, and one never tried reads as no try and no cause.
    /// Turned red by an endpoint named apart that is counted as the first dialled.
    #[test]
    fn an_endpoint_of_no_row_is_noted_nowhere() {
        let mut tries = EndpointTries::default();
        for apart in [
            EndpointAt::Named,
            EndpointAt::Unnamed,
            EndpointAt::Dial(usize::MAX),
        ] {
            tries.note(apart, Came::Tried);
            tries.note(apart, Came::Failed(REFUSED));
        }
        for n in 0..GROUP_SLOTS.end {
            let slot = LinkSlot::new(n).expect("a slot of the session's");
            assert_eq!(tries.read(slot, false), EndpointFacts::default(), "{n}");
        }
    }
}
