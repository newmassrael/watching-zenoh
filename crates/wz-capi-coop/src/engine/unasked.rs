// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a subscriber's column was not told of: a node whose link had no room for the column's get.
//!
//! Such a get goes on owing that link's leg as if it were asked (`SessionTables::wait_for_room`), so what
//! its column holds back for it waits still, and a link lost meanwhile cuts the gets left out of it and no
//! other. Once a link that lacked room has some, each of them ends its wait
//! (`SessionTables::links_have_room`), told that a node was not asked ([`GetOutcome::UNASKED`]) beside what
//! else its answer is short of, each of those nodes numbered as its link has room, apart from the count it
//! came with, and its column asks them again, each alone (`SessionApi::node_after`, `Comers::Roomed`): one
//! whose link has none still leaves its get waiting the same way. A get whose deadline passes first is told
//! of such a node beside that, and its column counts what it held.
//!
//! The wait is the reader's look at what it owes a link (`owed::OwedAnswers::ask_puts`), so a session
//! its program steps and one its own threads read come to it by one way, and no thread waits.
//!
//! [`GetOutcome::UNASKED`]: wz_capi_port::GetOutcome::UNASKED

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

/// The links of the faces `left` had no room for the request of the column's get `get`: it goes on owing
/// the legs of those the answer names, and waits for their room. Not that of a link whose session is over,
/// nor any of a get that is. A link of `routed` was asked by the router, whose one leg stands for all it
/// asked, so it owes one of its own from here on.
#[cold]
#[inline(never)]
pub(super) fn leave_unasked<L, C, Abi>(
    core: &mut EngineState<L, C, Abi>,
    get: PendingGetHandle,
    left: &registry::LinkLegs,
    routed: &registry::LinkLegs,
) -> registry::LinkLegs
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    let mut waits = registry::LinkLegs::NONE;
    let stands = |row: &&CoopGet<Abi>| row.fate() == GetFate::Standing;
    let Some(owed) = (tables(&core.app).kept_pending_get(get))
        .filter(stands)
        .map(|row| *row.owed())
    else {
        return waits;
    };
    let full = unasked_faces(core);
    let mut from = 0;
    while let Some(at) = left.next_owed(from) {
        from = at.saturating_add(1);
        let place = core.faces.face_mut(at);
        if !(owed.owes(at) || routed.owes(at))
            || !place.is_some_and(|place| place.facts.leave_unasked())
        {
            continue;
        }
        if owed.owes(at) || tables_mut(&mut core.app).owe_leg(get, at, LegOwes::Final) {
            let _ = waits.owe(at, LegOwes::Final);
        }
    }
    if !waits.is_empty() {
        tables_mut(&mut core.app).wait_for_room(get, waits.words(), full.words());
    }
    waits
}

/// A link that had no room for a column's get has some: each node left unasked is one that has room
/// since, and the gets that waited for them go on without, those that end to be handed out by the caller
/// as the hold's others are.
#[cold]
#[inline(never)]
pub(super) fn unasked_come<L, C, Abi>(core: &mut EngineState<L, C, Abi>)
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    let full = unasked_faces(core);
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
    tables_mut(&mut core.app).links_have_room(full.words());
}

/// The places of the faces left unasked.
pub(super) fn unasked_faces<L, C, Abi>(core: &EngineState<L, C, Abi>) -> registry::LinkLegs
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
