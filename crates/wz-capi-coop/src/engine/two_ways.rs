// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put or a delete that reaches a node both on a link and through a group, handed to the program
//! once (the policy `group-link-once`): how a Push's number is judged as it comes. The numbers
//! themselves, those given and those handed, are `wz_session_core::way_number`'s, whose records lie
//! by the places of the session's faces.
//!
//! What was handed is judged row by row: a subscriber limited to links that take in one way alone is
//! handed that way's copy, and one written since a number was handed is handed the copy that comes
//! after it. A session that asks each key of its peers (`key-set`) reads no number, as the two ways'
//! copies are put to its gate apart.

use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::ClockSource;
use wz_session_core::driver_loop::InPlaceRecord;
use wz_session_core::link_restriction::FaceLink;

use super::registry::FaceGroups;
use super::{link_sets, tables, CoopLinks, EngineState, FaceRec};

/// How a Push of a number came: who said it on its face (`FaceGroups::node_at`), and its number.
#[derive(Clone, Copy)]
pub(super) struct Way {
    sender: u64,
    number: u32,
}

impl Way {
    /// That of `record`, `None` for a Push of no number.
    #[inline(always)]
    pub(super) fn of(record: &InPlaceRecord<'_, '_>) -> Option<Self> {
        Some(Self {
            number: record.way_number()?,
            sender: record.sender(),
        })
    }

    /// The face the message was handed from as it came the other way, where it was, it having come
    /// on the face at place `at` now: the rows that hear both are handed nothing more for it. Handed
    /// from here on where it was not. `None` where the session keeps no numbers and where no link to
    /// the node is up.
    #[inline(never)]
    pub(super) fn told_through<L, C, Abi>(
        self,
        state: &mut EngineState<L, C, Abi>,
        at: usize,
    ) -> Option<FaceLink>
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        let tables = tables(&state.app);
        if !tables.key_gate_open() {
            return None;
        }
        let rows = tables.rows_written();
        let ways = state.engine.two_ways.as_deref_mut()?;
        let faces = &state.faces;
        let other = if self.sender == 0 {
            ways.on_link(at, self.number, rows)
        } else {
            let node = FaceRec::node_at(faces, at, self.sender)?;
            ways.in_group(at, self.number, rows, |link| {
                FaceRec::peer_at(faces, link) == Some(node)
            })
        }?;
        faces
            .get(other)
            .map(|place| link_sets::face_link(&place.row))
    }
}

#[cfg(test)]
impl<L, C, Abi> super::Session<L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// Give the next message sent both ways the number `number`, with nothing heard so far.
    pub(crate) fn way_numbers_from(&self, number: u32) {
        let mut core = self.live().expect("an open session");
        let ways = core.0.engine.two_ways.as_mut();
        let ways = ways.expect("a session that keeps numbers");
        *ways = wz_session_core::way_number::WayNumbers::of(ways.places(), number)
            .expect("a block for them");
    }

    /// How many places the session keeps numbers for: `None` for one that keeps none.
    pub(crate) fn way_number_places(&self) -> Option<usize> {
        let core = self.live().expect("an open session");
        core.0.engine.two_ways.as_deref().map(|ways| ways.places())
    }
}
