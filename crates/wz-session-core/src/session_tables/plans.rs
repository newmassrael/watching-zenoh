// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery plan of each key a peer declared: which subscribers a message from that peer on
//! the key reaches, compiled where what decides it changes and read, never worked out, where the
//! message arrives. The receive is a control plane that writes the session's routing state and a
//! data plane that carries out what it compiled, as a forwarding element's RIB compiles its FIB
//! (RFC 3746, the ForCES framework): no message pays for a match, and none pays more for its
//! traffic's shape (`docs/design/one-message-paths.md`, Receive).
//!
//! A plan keeps its key in the tables' own key space, beside the face's class and link it was
//! asked for, so the door that moves the subscribers' rows and the key gate
//! ([`super::rows_door::RowsDoor`]) compiles every plan again from what it holds alone. Its
//! fields are this module's: a plan changes only through the calls the door makes.

use core::num::NonZeroU8;

use crate::bounded::KeyBacking;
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

/// A row of the plans' table: a key a peer declared, the face it declared it on, and what a
/// message on it from that face reaches.
#[derive(Debug)]
pub struct PlanRow<Key> {
    key: Key,
    face: PlanFace,
    facts: KeyFacts,
    answer: Answer,
}

impl<Key: KeyBacking> PlanRow<Key> {
    /// The plan of `key`, kept as `key`'s text in the tables' key space, for a message from
    /// `face`, compiled against the key gate `gate` and the subscribers' `rows`.
    pub(super) fn compiled<'r>(
        key: Key,
        face: PlanFace,
        gate: KeyGate<'_>,
        rows: impl Iterator<Item = (usize, RowRef<'r>)>,
    ) -> Self {
        let facts = KeyFacts::of(key.as_str());
        let mut plan = Self {
            key,
            face,
            facts,
            answer: Answer::Reaches(PlannedRows::EMPTY),
        };
        plan.compile(gate, rows);
        plan
    }

    /// What the plan answers a message on its key from a face of `class` through `link`: what
    /// it was compiled to, for the class and link it was compiled for, and [`Planned::Unplanned`]
    /// for any other, whose rows and verdict it does not say.
    pub(super) fn planned_for(&self, class: Option<ClassId>, link: FaceLink) -> Planned<'_> {
        if self.face.class != class || self.face.link != link {
            return Planned::Unplanned;
        }
        self.planned()
    }

    /// What the plan answers.
    pub(super) fn planned(&self) -> Planned<'_> {
        match &self.answer {
            Answer::Reaches(set) => Planned::Reaches(set),
            Answer::Refused(counter) => Planned::Refused(*counter),
            Answer::Unplanned => Planned::Unplanned,
        }
    }

    /// The key the plan is of.
    #[cfg(test)]
    pub(super) fn key(&self) -> &str {
        self.key.as_str()
    }

    /// Whether the plan is of a key the peer of the face at `owner` declared.
    pub(super) const fn owned_by(&self, owner: u32) -> bool {
        self.face.owner == owner
    }

    /// Compile the plan again for its face, now `face`.
    pub(super) fn restate<'r>(
        &mut self,
        face: PlanFace,
        gate: KeyGate<'_>,
        rows: impl Iterator<Item = (usize, RowRef<'r>)>,
    ) {
        self.face = face;
        self.compile(gate, rows);
    }

    /// Compile the plan whole: the key gate asked of the key for the face's class, a copy of it
    /// so that no refusal is counted for a message no one sent, then every row matched by the
    /// rule every walk of the subscribers keeps ([`row_reaches`]).
    pub(super) fn compile<'r>(
        &mut self,
        gate: KeyGate<'_>,
        rows: impl Iterator<Item = (usize, RowRef<'r>)>,
    ) {
        let mut asked = gate;
        let key = self.key.as_str();
        self.answer = match peer_admission(&mut asked, key, self.face.class) {
            Err(refusal) => Answer::Refused(refusal.counter()),
            // A key deeper than the matcher's bound reaches no row.
            Ok(_) if past_matcher_depth(key, self.facts) => Answer::Reaches(PlannedRows::EMPTY),
            Ok(_) => {
                let mut set = PlannedRows::EMPTY;
                let mut whole = true;
                for (place, row) in rows {
                    if row_reaches(&row, key, self.facts, HeardFrom::Peer(self.face.link)) {
                        whole &= set.insert(place);
                    }
                }
                if whole {
                    Answer::Reaches(set)
                } else {
                    Answer::Unplanned
                }
            }
        };
    }

    /// The subscriber's row `row` was written at `place`: the plan reaches it where the key
    /// does.
    pub(super) fn row_written(&mut self, place: usize, row: &RowRef<'_>) {
        let Answer::Reaches(set) = &mut self.answer else {
            return;
        };
        if past_matcher_depth(self.key.as_str(), self.facts) {
            return;
        }
        if row_reaches(
            row,
            self.key.as_str(),
            self.facts,
            HeardFrom::Peer(self.face.link),
        ) && !set.insert(place)
        {
            self.answer = Answer::Unplanned;
        }
    }

    /// The row at `place` goes: the plan reaches it no more.
    pub(super) fn row_going(&mut self, place: usize) {
        if let Answer::Reaches(set) = &mut self.answer {
            set.remove(place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded::Storage;
    use core::mem::{align_of, size_of};

    /// A plan of the build's own policy is its key, its face, its key's facts and its answer, and
    /// nothing beside: the sum of the parts, rounded up to the row's alignment. Turned red by a
    /// field added to a plan, which every row of the plans' table would carry.
    #[test]
    fn a_plan_row_is_its_key_face_facts_and_answer() {
        type Key = <crate::built_tables::Built as Storage>::Key;
        let parts =
            size_of::<Key>() + size_of::<PlanFace>() + size_of::<KeyFacts>() + size_of::<Answer>();
        let align = align_of::<PlanRow<Key>>();
        assert!(
            size_of::<PlanRow<Key>>() <= parts.div_ceil(align) * align,
            "a plan is {} bytes, its parts {parts}",
            size_of::<PlanRow<Key>>()
        );
        assert_eq!(
            size_of::<PlannedRows>(),
            super::super::SUBSCRIBER_ROWS.div_ceil(64) * 8,
            "a plan's rows are a word of bits for each 64 places of the table of entities"
        );
    }
}
