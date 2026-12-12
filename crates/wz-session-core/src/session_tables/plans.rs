// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery plan of each key a peer declared: which subscribers a message from that peer on
//! the key reaches, compiled where what decides it changes and read, never worked out, where the
//! message arrives. The receive is a control plane that writes the session's routing state and a
//! data plane that carries out what it compiled, as a forwarding element's RIB compiles its FIB
//! (RFC 3746, the ForCES framework): no message pays for a match, and none pays more for its
//! traffic's shape (`docs/design/one-message-paths.md`, Receive).
//!
//! A plan is compiled where a message reads it at an epoch of the subscribers' rows and the key
//! gate other than the one it was compiled at ([`super::rows_door::RowsDoor`]): a move of the
//! rows walks no plan, and the walk a message would make is made once for every message after it
//! until the rows move again. Its fields are this module's.

use core::num::NonZeroU8;

use crate::key_gate::{ClassId, KeyGate};
use crate::keyexpr_match::KeyFacts;
use crate::link_restriction::FaceLink;
use crate::match_set::PlaceSet;
use crate::pubsub::{past_matcher_depth, peer_admission, row_reaches, HeardFrom, RowRef};

/// The places of the one table of entities a plan reaches: a bit for every place the table has at
/// the build's bound, so a plan of a table held to that bound names every row its key reaches,
/// whatever place the row took.
pub type PlannedRows = PlaceSet<{ super::SUBSCRIBER_ROWS.div_ceil(64) }>;

/// The face a plan is compiled for: the place of the face whose peer declared the key in the
/// session's table of faces, which the plan goes with ([`super::SessionTables::forget_face_plans`]),
/// the class the key gate asks the key for, and the link the subscribers' rows admit a message
/// through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanFace {
    /// The face's place in the session's table of faces.
    pub owner: u32,
    /// The declared peer the face's peer is, `None` for one the image does not declare.
    pub class: Option<ClassId>,
    /// The link the face came in on.
    pub link: FaceLink,
}

/// What a plan answers a message on its key from the face it was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Planned<'a> {
    /// Hand it to the subscribers' rows at these places of the one table of entities, in their
    /// order: the key gate admitted the key.
    Reaches(&'a PlannedRows),
    /// The key gate refused the key: count the refusal in this counter
    /// ([`KeyGate::count_refusal`]), and reach no row.
    Refused(NonZeroU8),
    /// The key reaches a row past the places a plan holds, which only a table that grows past
    /// the build's bound places one at: the message walks the rows.
    Unplanned,
}

/// A plan's answer, as it keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Reaches(PlannedRows),
    Refused(NonZeroU8),
    Unplanned,
}

/// A row of the plans' table: the face whose peer declared a key, the epoch of the subscribers'
/// rows and of the key gate the plan was compiled at, and what a message on the key reaches.
///
/// A plan is compiled where a message reads it and finds it compiled at another epoch or for
/// another class or link, and is read as it stands until either moves: no move of the rows or of
/// the gate walks the plans, and a message on a key whose rows did not move matches no row. The
/// key is the message's own, which names the plan's alias by its id alone, so the plan keeps none.
#[derive(Debug)]
pub struct PlanRow {
    face: PlanFace,
    compiled_at: u64,
    answer: Answer,
}

impl PlanRow {
    /// The plan of a key the peer of the face at `owner` declared, compiled at no epoch, so the
    /// first message on it compiles it: `epoch` is the epoch the rows stand at as it is bound.
    pub(super) const fn bound(owner: u32, epoch: u64) -> Self {
        Self {
            face: PlanFace {
                owner,
                class: None,
                link: FaceLink::UNNAMED,
            },
            compiled_at: epoch.wrapping_sub(1),
            answer: Answer::Unplanned,
        }
    }

    /// What the plan answers a message on `key` from a face of `class` through `link`, the
    /// rows and the gate standing at `epoch`: compiled first against the key gate `gate` and the
    /// subscribers' rows `rows` gives, where it was compiled at another epoch or for another
    /// class or link.
    pub(super) fn answer<'r, I>(
        &mut self,
        key: &str,
        (class, link): (Option<ClassId>, FaceLink),
        epoch: u64,
        gate: KeyGate<'_>,
        rows: impl FnOnce() -> I,
    ) -> Planned<'_>
    where
        I: Iterator<Item = (usize, RowRef<'r>)>,
    {
        if self.compiled_at != epoch || self.face.class != class || self.face.link != link {
            self.face.class = class;
            self.face.link = link;
            self.compiled_at = epoch;
            self.answer = compiled(key, class, link, gate, rows());
        }
        match &self.answer {
            Answer::Reaches(set) => Planned::Reaches(set),
            Answer::Refused(counter) => Planned::Refused(*counter),
            Answer::Unplanned => Planned::Unplanned,
        }
    }

    /// Whether the plan is of a key the peer of the face at `owner` declared.
    pub(super) const fn owned_by(&self, owner: u32) -> bool {
        self.face.owner == owner
    }
}

/// What a message on `key` from a face of `class` through `link` reaches: the key gate asked of
/// the key, a copy of it so that no refusal is counted for a message no one sent, then every row
/// matched by the rule every walk of the subscribers keeps ([`row_reaches`]). Out of line: one
/// body for every reader of a plan.
#[inline(never)]
fn compiled<'r>(
    key: &str,
    class: Option<ClassId>,
    link: FaceLink,
    gate: KeyGate<'_>,
    rows: impl Iterator<Item = (usize, RowRef<'r>)>,
) -> Answer {
    #[cfg(test)]
    COMPILES.with(|count| count.set(count.get() + 1));
    let mut asked = gate;
    let facts = KeyFacts::of(key);
    match peer_admission(&mut asked, key, class) {
        Err(refusal) => Answer::Refused(refusal.counter()),
        // A key deeper than the matcher's bound reaches no row.
        Ok(_) if past_matcher_depth(key, facts) => Answer::Reaches(PlannedRows::EMPTY),
        Ok(_) => {
            let mut set = PlannedRows::EMPTY;
            for (place, row) in rows {
                if row_reaches(&row, key, facts, HeardFrom::Peer(link)) && !set.insert(place) {
                    return Answer::Unplanned;
                }
            }
            Answer::Reaches(set)
        }
    }
}

// How many plans were compiled on this thread: a test reads the difference.
#[cfg(test)]
std::thread_local! {
    pub(crate) static COMPILES: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, size_of};

    /// A plan is its face, the epoch it was compiled at and its answer, and nothing beside: the
    /// sum of the parts, rounded up to the row's alignment. Turned red by a field added to a plan,
    /// which every row of the plans' table would carry.
    #[test]
    fn a_plan_row_is_its_face_epoch_and_answer() {
        let parts = size_of::<PlanFace>() + size_of::<u64>() + size_of::<Answer>();
        let align = align_of::<PlanRow>();
        assert!(
            size_of::<PlanRow>() <= parts.div_ceil(align) * align,
            "a plan is {} bytes, its parts {parts}",
            size_of::<PlanRow>()
        );
        assert_eq!(
            size_of::<PlannedRows>(),
            super::super::SUBSCRIBER_ROWS.div_ceil(64) * 8,
            "a plan's rows are a word of bits for each 64 places of the table of entities"
        );
    }
}
