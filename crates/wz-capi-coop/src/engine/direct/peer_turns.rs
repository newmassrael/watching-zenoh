// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The links of one peer read in the order they were made. A peer that lost its link dials again and
//! speaks on the new link while the old one holds what it said before: each link is a face of its own
//! and is read as its input comes, so the new link's values would be handed among the old one's.
//!
//! The look that brings a link up has every older link of the same peer go ahead of it: the new one is
//! served its time and none of its input is taken until each of those was read dry once, or ended.
//! A peer that keeps several links is held up by one step of each. A new link waits for no longer than
//! its own lease, which counts from its handshake as nothing of it is read meanwhile.

use super::*;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Have `face`, whose link this look brought up, read behind the links its peer made before it.
    #[cold]
    #[inline(never)]
    pub(super) fn turn_behind_older(&self, face: &DirectFace<L, C, Abi>) {
        let mut waits = false;
        for older in self.direct.walked() {
            if older.site.facts().read().established && Self::made_before(older, face) {
                older.words.owes.go_ahead();
                self.wake_face(older);
                waits = true;
            }
        }
        if waits {
            face.words.owes.wait_older();
        }
    }

    /// Whether `older`'s link is one of the same peer as `face`'s and was made before it. Two links
    /// that ran the multilink extension are of one session, whose sequence numbers order them.
    // Out of line: a link that came up and one that waits both ask it of every other.
    #[inline(never)]
    fn made_before(older: &DirectFace<L, C, Abi>, face: &DirectFace<L, C, Abi>) -> bool {
        let (its, own) = (older.site.facts(), face.site.facts());
        if older.at() == face.at() || !own.node().is_some_and(|node| its.reaches(node.as_slice())) {
            return false;
        }
        #[cfg(feature = "transport-multilink")]
        if its.joins() && own.joins() {
            return false;
        }
        // No row keeps its link's number where nothing is asked by it: a link that waits itself is
        // then not waited for, so no two wait for each other.
        #[cfg(feature = "queryable")]
        let before = older.generation() < face.generation();
        #[cfg(not(feature = "queryable"))]
        let before = !older.words.owes.word().behind_older();
        before
    }

    /// Whether the step of `face` at `now_ms`, whose link is read behind an older one, takes none of
    /// its input still. The older ones are woken again: a wake that came while one was stepped is
    /// written over by the due that step left.
    #[cold]
    #[inline(never)]
    pub(super) fn waits_for_older(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        now_ms: u64,
    ) -> bool {
        let mut waits = false;
        if !pump_of(slot).is_some_and(|pump| pump.lease_came(now_ms)) {
            for older in self.direct.walked() {
                if older.words.owes.word().ahead() && Self::made_before(older, face) {
                    self.wake_face(older);
                    waits = true;
                }
            }
        }
        if !waits {
            face.words.owes.read_after_older();
        }
        waits
    }

    /// `face`'s link, which others of its peer wait for, was read dry or is over: they are read.
    #[cold]
    #[inline(never)]
    pub(super) fn older_ran_dry(&self, face: &DirectFace<L, C, Abi>) {
        face.words.owes.ran_dry();
        for waiting in self.direct.walked() {
            if waiting.words.owes.word().behind_older() {
                self.wake_face(waiting);
            }
        }
    }
}
