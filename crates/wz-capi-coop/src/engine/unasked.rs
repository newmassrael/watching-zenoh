// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a subscriber's column was not told of: a node whose link had no room for the column's get.
//!
//! Such a get goes on owing that link's leg as if it were asked (`SessionTables::wait_for_room`), so what
//! its column holds back for it waits still, and a link lost meanwhile cuts the gets left out of it and no
//! other. Once a link that lacked room has some, each get left out of it ends as the links it was asked of
//! are done (`SessionTables::links_have_room`), told that a node was not asked ([`GetOutcome::UNASKED`])
//! beside what else its answer is short of, and with the legs it ended with (`Session::tell_legs`), whose
//! nodes its column asks again, each alone: one whose link has no room still leaves its get waiting the same
//! way. A get whose deadline passes first ends with those legs too.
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

/// What a get is told of a peer it leaves out: that it was not asked, but, beside the links whose room it
/// waits for (`waited`), as of one that was lost. That one is not asked of is those links' word at its end
/// then, which its column reads by the legs left, and no leg is left to say so of this one.
pub(super) fn left_out(waited: &registry::LinkLegs) -> GetFate {
    if waited.is_empty() {
        GetFate::Unasked
    } else {
        GetFate::Lost
    }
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
    for (at, place) in core.faces.placed() {
        if !left.contains(at)
            || !(owed.owes(at) || routed.contains(at))
            || place.facts.standing().is_none()
        {
            continue;
        }
        if owed.owes(at) || tables_mut(&mut core.app).owe_leg(get, at, LegOwes::Final) {
            let _ = waits.insert(at);
        }
    }
    if !waits.is_empty() {
        tables_mut(&mut core.app).wait_for_room(get, waits.words());
    }
    waits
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
        while let Some(at) = faces.next_from(from) {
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

    /// Ask each link left unasked whether it has room now: the gets that stand for those that do end
    /// their wait, whose columns ask again; each of the others is looked at again. Made by the reader's
    /// look at what it owes, with nothing of the session held.
    #[cold]
    #[inline(never)]
    pub(super) fn look_unasked(&self) {
        let faces = {
            let Some(mut held) = self.live() else {
                return;
            };
            let faces = tables_mut(&mut held.0.app).unasked_links();
            if faces.is_empty() {
                self.unasked.store(false, Ordering::Release);
                return;
            }
            faces
        };
        let (mut come, mut rest) = (registry::LinkLegs::NONE, registry::LinkLegs::NONE);
        let mut from = 0;
        while let Some(at) = faces.next_owed(from) {
            from = at.saturating_add(1);
            let of = if self.has_room(at) {
                &mut come
            } else {
                &mut rest
            };
            let _ = of.owe(at, LegOwes::Final);
        }
        self.wait_for_unasked(&rest);
        if come.is_empty() {
            return;
        }
        let Some(mut held) = self.live() else {
            return;
        };
        let tables = tables_mut(&mut held.0.app);
        tables.links_have_room(come.words());
        // One found without room since the look began is one this looked at, or keeps the word.
        if !tables.unasked_links().owes_but(come.words()) {
            self.unasked.store(false, Ordering::Release);
        }
        self.end_held(held);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A peer left out is one that was not asked, but beside a link whose room the get waits for, whose
    /// leg takes that word at the get's end. Turned red by one word for both (`left_out`), under which
    /// the peer refused beside such a link is told by nothing.
    #[test]
    fn a_peer_left_out_beside_a_link_waited_for_is_told_as_one_lost() {
        let mut waited = registry::LinkLegs::NONE;
        assert_eq!(left_out(&waited), GetFate::Unasked);
        let _ = waited.owe(1, LegOwes::Final);
        assert_eq!(left_out(&waited), GetFate::Lost);
    }
}
