// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a face's link said of its peer, held while the link is up, and whether the session the
//! facts were read off still stands; with the count of the faces whose facts stand.
//!
//! A face's facts move four ways alone: its link says them (`HeldFacts::say`), the link comes up and
//! they stand (`HeldFacts::stand`), a step of the link sees its session end (`HeldFacts::end`), and
//! the link is lost (`HeldFacts::lose`). Each takes the session's count of the faces whose facts stand (`FacesStanding`), and nothing
//! outside this module writes the facts or the mark of their end, so no move leaves the count
//! behind and a read of how many faces stand walks no face.

use super::UpFacts;
use wz_session_core::bounded::ZeroOption;

/// How many of the session's faces hold facts whose session stands: what a step's report counts
/// as the faces up, kept by each move of a face's facts (`HeldFacts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FacesStanding {
    count: u16,
    /// How many of them tell their peer the dictionary's keys (`UpFacts::keys_told`), so a
    /// declaration asks no face for it.
    #[cfg(feature = "shared-key-ids")]
    apart: u16,
}

// No face standing, `Self::NONE`.
wz_session_core::zero_empty!(FacesStanding {
    count,
    #[cfg(feature = "shared-key-ids")]
    apart
});

impl FacesStanding {
    /// The count of a session none of whose faces holds facts, as an open leaves it zero
    /// (`ZeroEmpty`).
    #[cfg(test)]
    pub(super) const NONE: Self = Self {
        count: 0,
        #[cfg(feature = "shared-key-ids")]
        apart: 0,
    };

    /// How many faces' facts stand.
    pub(super) fn count(&self) -> usize {
        usize::from(self.count)
    }

    /// Whether some face stands and none that does tells its peer the dictionary's keys.
    #[cfg(feature = "shared-key-ids")]
    pub(super) fn all_share_ids(&self) -> bool {
        self.count != 0 && self.apart == 0
    }

    /// Count the move of a face's facts that stood where `was`, and stand where `is`.
    fn moved(&mut self, was: bool, is: bool) {
        // A count out of step with the faces is found by the read that holds it to them.
        self.count = self
            .count
            .wrapping_add(u16::from(is))
            .wrapping_sub(u16::from(was));
    }

    /// Count no more how the facts that stood as `was` named keys, none where none did.
    #[cfg(feature = "shared-key-ids")]
    fn went(&mut self, was: Option<&UpFacts>) {
        self.apart = self
            .apart
            .wrapping_sub(was.map_or(0, |facts| u16::from(facts.keys_told.tells(true))));
    }

    /// Count how the `facts` that stand from now on name keys.
    #[cfg(feature = "shared-key-ids")]
    fn came(&mut self, facts: &UpFacts) {
        self.apart = self
            .apart
            .wrapping_add(u16::from(facts.keys_told.tells(true)));
    }
}

/// The facts a face's link said of its peer as it came up, kept until the link is lost, so the
/// loss is told by them, and read as standing while the link's session does.
pub(super) struct HeldFacts {
    /// The facts, and what is so of the link of [`Self::DOWN`] and the marks after it.
    facts: ZeroOption<UpFacts, u8>,
    /// How many nodes the session had come to reach with the link's (`GetRoom::nodes_came`), kept
    /// past the link, whose facts tell whether it is up.
    #[cfg(all(feature = "advanced", feature = "query", feature = "listen"))]
    came: u32,
    /// That count as the link had room again for a get it had none for, zero where it never lacked it
    /// ([`Self::has_room_again`]).
    #[cfg(all(wz_asks_again, feature = "listen"))]
    roomed: u32,
}

impl Default for HeldFacts {
    /// The facts of a face whose link has not come up.
    // Not a constant: a constant of this size is copied from the image's read-only data wherever
    // it is written, where this writes the two fields alone.
    fn default() -> Self {
        Self {
            facts: ZeroOption::none_beside(0),
            #[cfg(all(feature = "advanced", feature = "query", feature = "listen"))]
            came: 0,
            #[cfg(all(wz_asks_again, feature = "listen"))]
            roomed: 0,
        }
    }
}

// No facts, of a session that did not end.
wz_session_core::zero_empty!(HeldFacts {
    facts,
    #[cfg(all(feature = "advanced", feature = "query", feature = "listen"))]
    came,
    #[cfg(all(wz_asks_again, feature = "listen"))]
    roomed,
});

impl HeldFacts {
    /// The facts held stand for nothing: the link has not come up since it said them, or a step of it
    /// was seen to end its session.
    const DOWN: u8 = 1;
    /// The link came to its node once the session's opening was over, kept past the link.
    const LATER: u8 = 1 << 1;
    /// The link had no room for a column's get, which waits for it to have some (`unasked`).
    #[cfg(wz_asks_again)]
    const UNASKED: u8 = 1 << 2;
    /// The link came up ahead of the look that carries out what one that came up is owed
    /// (`Session::bring_up_ahead`), which that look takes (`Self::take_ahead`).
    #[cfg(all(feature = "listen", feature = "threads"))]
    const AHEAD: u8 = 1 << 3;

    /// Whether `mark` is so of the link.
    fn is(&self, mark: u8) -> bool {
        self.facts.beside() & mark != 0
    }

    /// Say whether `mark` is so of the link.
    fn mark(&mut self, mark: u8, so: bool) {
        let marks = self.facts.beside_mut();
        *marks = *marks & !mark | if so { mark } else { 0 };
    }

    /// Whether `mark` was so of the link, which it is no more.
    #[cfg(any(wz_asks_again, all(feature = "listen", feature = "threads")))]
    fn take(&mut self, mark: u8) -> bool {
        let was = self.is(mark);
        self.mark(mark, false);
        was
    }

    /// The facts, while the link is up, whether or not its session stands.
    pub(super) fn get(&self) -> Option<&UpFacts> {
        self.facts.as_ref()
    }

    /// Keep the count of the nodes the session came to reach with the one the link just came to,
    /// and whether it did so once the session's opening was over (`later`).
    #[cfg(all(feature = "advanced", feature = "query", feature = "listen"))]
    pub(super) fn number(&mut self, came: u32, later: bool) {
        self.came = came;
        self.mark(Self::LATER, later);
        #[cfg(wz_asks_again)]
        {
            self.roomed = 0;
        }
    }

    /// The link has room for the get it had none for, as the session's count of nodes comes to
    /// `nodes`. Beside the count its node came with: a column it was asked for already waits for no
    /// second coming of it.
    #[cfg(all(wz_asks_again, feature = "listen"))]
    pub(super) fn has_room_again(&mut self, nodes: u32) {
        self.roomed = nodes;
    }

    /// Keep that the link had no room for a column's get, where its session stands: whether it does.
    #[cfg(wz_asks_again)]
    pub(super) fn leave_unasked(&mut self) -> bool {
        let stands = self.standing().is_some();
        if stands {
            self.mark(Self::UNASKED, true);
        }
        stands
    }

    /// Whether the link had no room for a column's get ([`Self::leave_unasked`]).
    #[cfg(wz_asks_again)]
    pub(super) fn is_unasked(&self) -> bool {
        self.is(Self::UNASKED)
    }

    /// Take the word [`Self::leave_unasked`] kept: whether it was.
    #[cfg(wz_asks_again)]
    pub(super) fn take_unasked(&mut self) -> bool {
        self.take(Self::UNASKED)
    }

    /// The count the link's node is one of `of` by: zero for one that is not, and for the one node in a
    /// word's count that is numbered so.
    #[cfg(all(feature = "advanced", feature = "query", feature = "listen"))]
    pub(super) fn came(&self, of: wz_capi_port::Comers) -> u32 {
        use wz_capi_port::Comers;
        match of {
            Comers::Opening if self.is(Self::LATER) => 0,
            Comers::Opening | Comers::Later => self.came,
            #[cfg(wz_asks_again)]
            Comers::Roomed => self.roomed,
            #[cfg(not(wz_asks_again))]
            Comers::Roomed => 0,
        }
    }

    /// Keep that the link came up ahead of the look it is owed: [`Self::take_ahead`] says so once,
    /// and not of a link lost before that look.
    #[cfg(all(feature = "listen", feature = "threads"))]
    pub(super) fn came_ahead(&mut self) {
        self.mark(Self::AHEAD, true);
    }

    /// Whether the link came up ahead of the look that asks ([`Self::came_ahead`]), said once.
    #[cfg(all(feature = "listen", feature = "threads"))]
    pub(super) fn take_ahead(&mut self) -> bool {
        self.take(Self::AHEAD)
    }

    /// The facts to write what a read of the link adds to them, while the link is up. Whether
    /// they stand is not among them.
    #[cfg(any(
        feature = "connectivity",
        feature = "gossip",
        feature = "link-accessors"
    ))]
    pub(super) fn get_mut(&mut self) -> Option<&mut UpFacts> {
        self.facts.as_mut()
    }

    /// Keep that the session began to tell the link's peer its declarations
    /// ([`UpFacts::declared_to`]). Nothing for a face whose link is not up.
    #[cfg(all(feature = "session-counts", feature = "link-loss-detail"))]
    pub(super) fn declare_to(&mut self) {
        if let Some(facts) = self.facts.as_mut() {
            facts.declared_to = true;
        }
    }

    /// The facts, while the session they were read off stands.
    pub(super) fn standing(&self) -> Option<&UpFacts> {
        self.facts.as_ref().filter(|_| !self.is(Self::DOWN))
    }

    /// Keep what `facts` reads, what the face's link says of its peer, held and not standing until
    /// the link comes up (`Self::stand`). An earlier link's facts, and what this one said before,
    /// go before it is read, so nothing of them is left under it and the reading is made where it
    /// is kept.
    #[inline(always)]
    pub(super) fn say(&mut self, standing: &mut FacesStanding, facts: impl FnOnce() -> UpFacts) {
        self.lose(standing);
        self.facts.insert(facts());
        self.mark(Self::DOWN, true);
    }

    /// The link that said the facts held came up: they stand from now on, and are lent. `None` for
    /// a face whose link said none.
    #[inline(always)]
    pub(super) fn stand(&mut self, standing: &mut FacesStanding) -> Option<&UpFacts> {
        let stood = self.standing().is_some();
        self.mark(Self::DOWN, false);
        let facts = self.facts.as_ref()?;
        if !stood {
            standing.moved(false, true);
            #[cfg(feature = "shared-key-ids")]
            standing.came(facts);
        }
        Some(facts)
    }

    /// [`Self::say`] and [`Self::stand`] in one: what the tests of the moves bring a face up by.
    #[cfg(all(test, feature = "connectivity"))]
    pub(super) fn bring_up(
        &mut self,
        standing: &mut FacesStanding,
        facts: impl FnOnce() -> UpFacts,
    ) -> &UpFacts {
        self.say(standing, facts);
        self.stand(standing).expect("the facts said a moment ago")
    }

    /// Mark the facts held as read off a session that ended: the face no longer stands, and its
    /// facts stay until its link's loss is told by them. Nothing for a face that holds none.
    pub(super) fn end(&mut self, standing: &mut FacesStanding) {
        #[cfg(feature = "shared-key-ids")]
        standing.went(self.standing());
        let was = self.standing().is_some();
        self.mark(Self::DOWN, self.facts.is_some());
        standing.moved(was, false);
    }

    /// Let go of the facts with the link they were said over.
    pub(super) fn lose(&mut self, standing: &mut FacesStanding) {
        #[cfg(feature = "shared-key-ids")]
        standing.went(self.standing());
        let was = self.standing().is_some();
        self.facts.clear();
        // What the link's coming is numbered by alone is kept past it.
        *self.facts.beside_mut() &= Self::LATER;
        standing.moved(was, false);
    }
}

#[cfg(test)]
mod tests {
    use super::FacesStanding;

    /// The count a link has room again by takes no byte of a face's facts, which hold what they did
    /// before it and nothing more: the marks lie in the bytes the facts' alignment leaves ahead of
    /// them. Turned red by a mark or a count of its own beside them.
    #[cfg(all(wz_asks_again, feature = "listen"))]
    #[test]
    fn the_count_of_room_takes_no_byte_of_a_face() {
        use super::{HeldFacts, UpFacts, ZeroOption};
        /// The facts as they lay with a byte for each mark and no such count.
        #[allow(dead_code)]
        struct Without {
            facts: ZeroOption<UpFacts>,
            came: u32,
            marks: [bool; 4],
        }
        assert!(
            core::mem::size_of::<HeldFacts>() <= core::mem::size_of::<Without>(),
            "{} bytes, {} without it",
            core::mem::size_of::<HeldFacts>(),
            core::mem::size_of::<Without>()
        );
    }

    /// The count an open leaves as its zeroed image holds it is the count of no face standing.
    /// Turned red by a count whose empty value is not all zero bytes.
    #[test]
    fn a_zeroed_count_holds_no_face_standing() {
        // SAFETY: the count is `ZeroEmpty`: all zero bytes are a valid value of it.
        let zeroed: FacesStanding = unsafe { core::mem::zeroed() };
        assert_eq!(zeroed, FacesStanding::NONE);
        assert_eq!(zeroed.count(), 0);
    }
}
