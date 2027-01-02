// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put or a delete that reaches a node both on a link and through a group, handed to the program
//! once (the policy `group-link-once`): how a Push's number is judged as it comes. The numbers
//! themselves, those given and those handed, are `wz_session_core::way_number`'s, whose records lie
//! by the places of the session's faces.
//!
//! What was handed is judged row by row: a subscriber limited to links that take in one way alone is
//! handed that way's copy, and one written since a number was handed is handed the copy that comes
//! after it. In a session read by several threads the value one way brings while a callback of the
//! other way's runs may be handed before that callback returns: it is not known as handed, so its
//! copy is handed too, behind that callback, and the value heard last is the one put last. A session
//! that asks each key of its peers (`key-set`) reads no number, as the two ways' copies are put to
//! its gate apart.

use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::ClockSource;
use wz_session_core::driver_loop::InPlaceRecord;
use wz_session_core::link_restriction::FaceLink;
use wz_session_core::session_tables::PinnedFanOut;

use super::registry::FaceGroups;
use super::{link_sets, tables, CoopLinks, EngineState, FaceRec, LiveCore, Session};

/// How a Push of a number came: who said it on its face (`FaceGroups::node_at`), and its number.
#[derive(Clone, Copy)]
pub(super) struct Way {
    sender: u64,
    number: u32,
}

impl Way {
    /// That of `record`, `None` for a Push of no number. A session that keeps none has nothing to judge
    /// one by, so no chain is walked for it there.
    #[inline(always)]
    pub(super) fn of<L, C, Abi>(
        state: &EngineState<L, C, Abi>,
        record: &InPlaceRecord<'_, '_>,
    ) -> Option<Self>
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        state.engine.two_ways.as_ref()?;
        Some(Self {
            number: record.way_number()?,
            sender: record.sender(),
        })
    }

    /// The face the message was handed from as it came the other way, where it was, it having come
    /// on the face at place `at` now: the rows that hear both are handed nothing more for it. Handed
    /// from here on where it was not. `None` where the session keeps no numbers and where no link to
    /// the node is up. And whether its calls were said to run (`WayNumbers::begun`), which
    /// [`Runs`] ends.
    #[inline(never)]
    fn told_through<L, C, Abi>(
        self,
        state: &mut EngineState<L, C, Abi>,
        at: usize,
    ) -> (Option<FaceLink>, bool)
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        let tables = tables(&state.app);
        let Some(ways) = (state.engine.two_ways.as_deref_mut()).filter(|_| tables.key_gate_open())
        else {
            return (None, false);
        };
        let rows = tables.rows_written();
        let faces = &state.faces;
        let other = if self.in_group() {
            FaceRec::node_at(faces, at, self.sender).and_then(|node| {
                ways.in_group(at, self.number, rows, |link| {
                    FaceRec::peer_at(faces, link) == Some(node)
                })
            })
        } else {
            ways.on_link(at, self.number, rows)
        };
        let Some(other) = other else {
            // A session one thread reads runs no two calls at once.
            let beside = cfg!(wz_leaders) && state.engine.policy.concurrent_reads();
            if beside {
                ways.begun(at, self.in_group());
            }
            return (None, beside);
        };
        let first = faces.get(other);
        (first.map(|place| link_sets::face_link(&place.row)), false)
    }

    /// Whether a member of a group said it: a link's peer has no tag of its own.
    fn in_group(self) -> bool {
        self.sender != 0
    }
}

/// The calls of a numbered Push, which run until this is let go of: said to the numbers then, so a
/// value the other way brings meanwhile is not known as handed.
pub(super) struct Runs<'s, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    session: &'s Session<L, C, Abi>,
    at: usize,
    in_group: bool,
}

impl<L, C, Abi> Drop for Runs<'_, L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    fn drop(&mut self) {
        // A callback that closed the session took its numbers with it.
        let Some(mut held) = self.session.live() else {
            return;
        };
        if let Some(ways) = held.0.engine.two_ways.as_deref_mut() {
            ways.ended(self.at, self.in_group);
        }
    }
}

impl<L, C, Abi> Session<L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// Take the walk `fan` of a Push that came as `way` says on the face at place `at` past the rows
    /// its other copy was handed to. Answers what its caller holds until the calls of the walk
    /// returned.
    #[inline(always)]
    pub(super) fn handed_once<'s>(
        &'s self,
        held: &mut LiveCore<'_, L, C, Abi>,
        fan: &mut PinnedFanOut<'_>,
        (at, way): (usize, Way),
    ) -> Option<Runs<'s, L, C, Abi>> {
        let (first, begun) = way.told_through(&mut held.0, at);
        fan.told_through(first);
        // None is said to in a build whose reads are one at a time, whose caller then keeps none.
        (cfg!(wz_leaders) && begun).then(|| Runs {
            session: self,
            at,
            in_group: way.in_group(),
        })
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

    /// Of how many Pushes the session read the number since its open.
    pub(crate) fn numbers_read(&self) -> usize {
        self.takes
            .numbers_read
            .load(core::sync::atomic::Ordering::Relaxed)
    }

    /// How many places the session keeps numbers for: `None` for one that keeps none.
    pub(crate) fn way_number_places(&self) -> Option<usize> {
        let core = self.live().expect("an open session");
        core.0.engine.two_ways.as_deref().map(|ways| ways.places())
    }
}
