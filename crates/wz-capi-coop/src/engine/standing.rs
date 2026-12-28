// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a face's link said of its peer, held while the link is up, and whether the session the
//! facts were read off still stands; with the count of the faces whose facts stand.
//!
//! A face's facts move three ways alone: its link comes up (`HeldFacts::bring_up`), a step of the
//! link sees its session end (`HeldFacts::end`), and the link is lost (`HeldFacts::lose`). Each
//! takes the session's count of the faces whose facts stand (`FacesStanding`), and nothing
//! outside this module writes the facts or the mark of their end, so no move leaves the count
//! behind and a read of how many faces stand walks no face.

use super::UpFacts;
use wz_session_core::bounded::ZeroOption;
#[cfg(all(feature = "liveliness", wz_counts_others))]
use wz_session_core::session_zid::SessionZid;

/// How many of the session's faces hold facts whose session stands: what a step's report counts
/// as the faces up, kept by each move of a face's facts (`HeldFacts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FacesStanding {
    count: u16,
    /// How many of them name keys to their peer otherwise than by the dictionary's ids
    /// (`UpFacts::names_by_shared_ids`), so a declaration asks no face for it.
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

    /// Whether some face stands and each that does names keys to its peer by the dictionary's ids.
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
            .wrapping_sub(was.map_or(0, |facts| u16::from(!facts.names_by_shared_ids)));
    }

    /// Count how the `facts` that stand from now on name keys.
    #[cfg(feature = "shared-key-ids")]
    fn came(&mut self, facts: &UpFacts) {
        self.apart = self
            .apart
            .wrapping_add(u16::from(!facts.names_by_shared_ids));
    }
}

/// The facts a face's link said of its peer as it came up, kept until the link is lost, so the
/// loss is told by them, and read as standing while the link's session does.
pub(super) struct HeldFacts {
    facts: ZeroOption<UpFacts>,
    /// Whether a step of the link was seen to end its session: the face no longer stands.
    ended: bool,
    /// Whether the link was lost: its facts are read by nothing but the node they name
    /// (`Self::node`), which a face's lost tokens are told apart by.
    #[cfg(all(feature = "liveliness", wz_counts_others))]
    lost: bool,
}

// The mark lies in the bytes the facts' alignment leaves beside the end's: a face is no larger for
// the node it keeps.
#[cfg(all(feature = "liveliness", wz_counts_others, feature = "queryable"))]
const _: () = assert!(
    core::mem::size_of::<HeldFacts>() == core::mem::size_of::<(ZeroOption<UpFacts>, bool)>()
);

impl Default for HeldFacts {
    /// The facts of a face whose link has not come up.
    // Not a constant: a constant of this size is copied from the image's read-only data wherever
    // it is written, where this writes the two fields alone.
    fn default() -> Self {
        Self {
            facts: ZeroOption::NONE,
            ended: false,
            #[cfg(all(feature = "liveliness", wz_counts_others))]
            lost: false,
        }
    }
}

// No facts, of a session that did not end.
wz_session_core::zero_empty!(HeldFacts {
    facts,
    ended,
    #[cfg(all(feature = "liveliness", wz_counts_others))]
    lost
});

impl HeldFacts {
    /// The facts, while the link is up, whether or not its session stands.
    pub(super) fn get(&self) -> Option<&UpFacts> {
        self.facts.as_ref().filter(|_| self.link_is_up())
    }

    /// Whether the link the facts were said over is up, where they are held.
    #[inline(always)]
    fn link_is_up(&self) -> bool {
        #[cfg(all(feature = "liveliness", wz_counts_others))]
        {
            !self.lost
        }
        #[cfg(not(all(feature = "liveliness", wz_counts_others)))]
        {
            true
        }
    }

    /// The node the face's link reached, the last one's past its loss and until the next comes up:
    /// whose tokens a lost link still owes the retraction of (`Session::hand_lost_tokens`).
    #[cfg(all(feature = "liveliness", wz_counts_others))]
    pub(super) fn node(&self) -> Option<&SessionZid> {
        self.facts.as_ref()?.peer.as_ref()
    }

    /// The facts to write what a read of the link adds to them, while the link is up. Whether
    /// they stand is not among them.
    #[cfg(any(feature = "connectivity", feature = "link-accessors"))]
    pub(super) fn get_mut(&mut self) -> Option<&mut UpFacts> {
        let up = self.link_is_up();
        self.facts.as_mut().filter(|_| up)
    }

    /// Keep that the session began to tell the link's peer its declarations
    /// ([`UpFacts::declared_to`]). Nothing for a face whose link is not up.
    #[cfg(feature = "link-loss-detail")]
    pub(super) fn declare_to(&mut self) {
        let up = self.link_is_up();
        if let Some(facts) = self.facts.as_mut().filter(|_| up) {
            facts.declared_to = true;
        }
    }

    /// The facts, while the session they were read off stands.
    pub(super) fn standing(&self) -> Option<&UpFacts> {
        self.facts.as_ref().filter(|_| !self.ended)
    }

    /// Keep what `facts` reads, what the face's link said of its peer as it came up, standing, and
    /// lend it. An earlier link's facts go before it is read, so nothing of them is left under it
    /// and the reading is made where it is kept.
    #[inline(always)]
    pub(super) fn bring_up(
        &mut self,
        standing: &mut FacesStanding,
        facts: impl FnOnce() -> UpFacts,
    ) -> &UpFacts {
        #[cfg(feature = "shared-key-ids")]
        standing.went(self.standing());
        standing.moved(self.standing().is_some(), true);
        self.facts.clear();
        self.ended = false;
        #[cfg(all(feature = "liveliness", wz_counts_others))]
        {
            self.lost = false;
        }
        let facts = self.facts.insert(facts());
        #[cfg(feature = "shared-key-ids")]
        standing.came(facts);
        facts
    }

    /// Mark the facts held as read off a session that ended: the face no longer stands, and its
    /// facts stay until its link's loss is told by them. Nothing for a face that holds none.
    pub(super) fn end(&mut self, standing: &mut FacesStanding) {
        #[cfg(feature = "shared-key-ids")]
        standing.went(self.standing());
        let was = self.standing().is_some();
        self.ended = self.facts.is_some();
        standing.moved(was, false);
    }

    /// Let go of the facts with the link they were said over, but for the node they name where a
    /// lost link's tokens are told apart by it (`Self::node`).
    pub(super) fn lose(&mut self, standing: &mut FacesStanding) {
        #[cfg(feature = "shared-key-ids")]
        standing.went(self.standing());
        let was = self.standing().is_some();
        #[cfg(all(feature = "liveliness", wz_counts_others))]
        {
            self.lost = self.facts.is_some();
            self.ended = self.lost;
        }
        #[cfg(not(all(feature = "liveliness", wz_counts_others)))]
        {
            self.facts.clear();
            self.ended = false;
        }
        standing.moved(was, false);
    }
}

#[cfg(test)]
mod tests {
    use super::FacesStanding;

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
