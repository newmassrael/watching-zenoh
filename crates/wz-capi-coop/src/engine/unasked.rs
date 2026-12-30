// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a subscriber's column was not told of: a node whose link had no room for the column's get.
//!
//! Such a get stands on by a leg of its own (`registry::ROOM_PLACE`), so what its column holds back
//! for it waits still, until one of the links that lacked room has some, or is lost, or its deadline
//! passes. It ends then as one a node was not asked by ([`GetOutcome::Unasked`]), each of those
//! nodes numbered as its link has room, apart from the count it came with, and its column asks them
//! again, each alone (`SessionApi::node_after`, `Comers::Roomed`): one whose link has none still leaves its get waiting the same way.
//!
//! The wait is the reader's look at what it owes a link (`owed::OwedAnswers::ask_puts`), so a session
//! its program steps and one its own threads read come to it by one way, and no thread waits.
//!
//! [`GetOutcome::Unasked`]: wz_capi_port::GetOutcome::Unasked

use core::sync::atomic::Ordering;

use wz_session_core::get_legs::{LegColumn, LegOwes};
use wz_session_core::send_wire_error::SendWireError;

use super::*;

/// Whether a request its link did not take, for `why`, was refused for want of room alone: a send
/// that waits for none says nothing.
pub(super) fn wanted_room(why: Option<SendWireError>) -> bool {
    matches!(
        why,
        None | Some(SendWireError::NoRoom | SendWireError::Expired)
    )
}

/// The links of the faces `left` had no room for the request of the column's get `get`: it stands on
/// for them (`registry::ROOM_PLACE`). Whether it does: a link whose session is over is left to its
/// loss.
#[cold]
#[inline(never)]
pub(super) fn leave_unasked<L, C, Abi>(
    core: &mut EngineState<L, C, Abi>,
    get: PendingGetHandle,
    left: &registry::LinkLegs,
) -> bool
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    let mut waits = false;
    let mut from = 0;
    while let Some(at) = left.next_owed(from) {
        from = at.saturating_add(1);
        waits |= (core.faces.face_mut(at)).is_some_and(|place| place.facts.leave_unasked());
    }
    waits && tables_mut(&mut core.app).owe_leg(get, registry::ROOM_PLACE, LegOwes::Final)
}

/// A link that had no room for a column's get has some, or was lost: each node left unasked is one that
/// has room since, and the gets that stood on for them end, to be handed out by the caller
/// as the hold's others are.
#[cold]
#[inline(never)]
pub(super) fn unasked_come<L, C, Abi>(core: &mut EngineState<L, C, Abi>)
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    for (_, place) in core.faces.placed_mut() {
        if place.facts.take_unasked() {
            core.engine.node_came();
            #[cfg(feature = "listen")]
            place
                .facts
                .has_room_again(core.engine.get_room.nodes_came());
            #[cfg(not(feature = "listen"))]
            core.engine.get_room.has_room_again();
        }
    }
    let mut waited = registry::LinkLegs::NONE;
    let _ = waited.owe(registry::ROOM_PLACE, LegOwes::Final);
    let tables = tables_mut(&mut core.app);
    let mut cursor = 0;
    while let Some(get) = tables.next_owing_get(registry::ROOM_PLACE, &mut cursor) {
        let _ = tables.settle_get_issue(get, waited.words(), None);
    }
}

/// The places of the faces left unasked.
fn unasked_faces<L, C, Abi>(core: &EngineState<L, C, Abi>) -> registry::LinkLegs
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    let mut faces = registry::LinkLegs::NONE;
    for (at, place) in core.faces.placed() {
        if place.facts.is_unasked() {
            let _ = faces.owe(at, LegOwes::Final);
        }
    }
    faces
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Have the reader look at each of `faces` for the room its link lacked
    /// ([`Self::look_unasked`]). With nothing of the session held.
    #[cold]
    #[inline(never)]
    pub(super) fn wait_for_unasked(&self, faces: &registry::LinkLegs) {
        let mut from = 0;
        while let Some(at) = faces.next_owed(from) {
            from = at.saturating_add(1);
            if let Some(face) = self.direct.get(at) {
                self.look_again(face, false);
            }
        }
    }

    /// Whether a face may be left unasked: what a look asks before it takes the session's lock.
    #[inline(always)]
    pub(super) fn leaves_unasked(&self) -> bool {
        self.unasked.load(Ordering::Acquire)
    }

    /// Ask each link left unasked whether it has room now: where one does, the gets that stand for
    /// them end and their columns ask again; where none does, each is looked at again. Made by the
    /// reader's look at what it owes, with nothing of the session held.
    #[cold]
    #[inline(never)]
    pub(super) fn look_unasked(&self) {
        let faces = {
            let Some(held) = self.live() else {
                return;
            };
            let faces = unasked_faces(&held.0);
            if faces.is_empty() {
                self.unasked.store(false, Ordering::Release);
                return;
            }
            faces
        };
        let mut from = 0;
        let mut some = false;
        while let Some(at) = faces.next_owed(from).filter(|_| !some) {
            from = at.saturating_add(1);
            some = self.has_room(at);
        }
        if !some {
            return self.wait_for_unasked(&faces);
        }
        let Some(mut held) = self.live() else {
            return;
        };
        self.unasked.store(false, Ordering::Release);
        unasked_come(&mut held.0);
        self.end_held(held);
    }
}
