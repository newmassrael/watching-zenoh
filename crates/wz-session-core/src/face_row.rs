// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session half of a face's row: what the session keeps of one face under its one lock. The
//! columns of what the face's peer wrote and what the session asked of it: the peer's tables, how
//! the face reads its peer's Responses, and whether the tokens its peer declared are still to be
//! retracted. The face's number and the life of its link are its peer's row's
//! (`crate::peer_row::PeerRow`), which holds this half. A get's legs are
//! its own row's ([`crate::get_legs::OwedLegs`]), not the face's. The read half of
//! a face (the walk of a batch, the pump's due time, whether the face rests) is held under the
//! face's own read slot, apart from the session's lock, and is not here.
//!
//! A row is written where it lies and never moved: the peer's tables make it many kilobytes. Its
//! set columns are written over zero bytes ([`FaceRow::write_set_over_zero`]; the rows its peer
//! writes lie in the session's pools), before the face's number and life are written in the peer's
//! row that holds it; until those are, only its peer's tables are reached, through the row's place
//! ([`FaceRow::peer_at`]). A region lays a row out at its open and its face is made later, so the
//! region's row is in that state between the two.

use core::ptr::addr_of_mut;

use crate::bounded::{Storage, ZeroEmpty};
use crate::dropped::DroppedLog;
use crate::limits::SessionLimits;
use crate::peer_tables::PeerTables;
use crate::reask::Reask;

/// The session half of one face's row, its peer's tables of the storage policy `P`, its read of
/// its peer's Responses `R` (`()` in a session that
/// asks no get). See the module.
pub struct FaceRow<P: Storage = crate::bounded::Profile, R = ()> {
    /// What the face's peer wrote and is owed.
    pub peer: PeerTables<P>,
    /// How the face reads its peer's Responses: the receive side of shared memory.
    pub replies: R,
    /// The face's link was lost and the tokens its peer declared are still to be retracted to the
    /// liveliness subscribers: they stay in `peer` until each `Delete` is taken, or until the
    /// face goes.
    pub retracting: bool,
    /// The face's link may lose a declaration of its peer's with nobody told
    /// (`SessionLinkActions::brings_each_once`), so what the peer did not declare is not known to
    /// be absent, whatever end of its declarations arrived. Said of each link as it comes up.
    pub loses_unseen: bool,
    /// The face's peer tells a declaration only where an Interest of the session's asks for it, and
    /// lets go of it, retracting it no more, as the last of them ends: zenoh's router to a peer
    /// (`zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `.remove_simple_resource_interest(msg.id);`). Said of each link as it comes up.
    pub tells_as_asked: bool,
    /// What a write filter answers of the face's link, as its endpoint or its node states it in
    /// place of the session's `write-filter-scope`: `None` for the session's. Said of each link as
    /// it comes up.
    #[cfg(feature = "link-write-filter")]
    pub write_filter: Option<crate::link_settings::LinkWriteFilter>,
    /// What the session dropped of what the face's peer sent since its link came up, as its log is
    /// told of it: nothing in a build that writes no log.
    pub dropped: DroppedLog,
    /// Where the face stands in asking its peer again for what a link that loses frames may have lost
    /// of its declarations: nothing in a build that asks for none of it.
    pub reask: [Reask; crate::sn::LOST_DECLARATIONS_ARE_ASKED as usize],
}

impl<P: Storage, R: Default> FaceRow<P, R> {
    /// Write the set columns of the row at `at` but its peer's tables, each once, through a
    /// pointer to it: the read of its peer's Responses at its empty value, nothing being retracted.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it.
    unsafe fn write_unpeered(at: *mut Self) {
        // A column added to the row and not written here or by the peer's makers would be read
        // uninitialised. This names every column with no `..`, so adding one without naming it
        // here (and so without writing it) does not compile.
        let _every_column_is_written = |row: &Self| {
            let Self {
                peer: _,
                replies: _,
                retracting: _,
                loses_unseen: _,
                tells_as_asked: _,
                #[cfg(feature = "link-write-filter")]
                    write_filter: _,
                dropped: _,
                reask: _,
            } = row;
        };
        // SAFETY: the caller's contract; each column is written once through a pointer to it.
        unsafe {
            addr_of_mut!((*at).replies).write(R::default());
            addr_of_mut!((*at).retracting).write(false);
            addr_of_mut!((*at).loses_unseen).write(false);
            addr_of_mut!((*at).tells_as_asked).write(false);
            #[cfg(feature = "link-write-filter")]
            addr_of_mut!((*at).write_filter).write(None);
            addr_of_mut!((*at).dropped).write(DroppedLog::default());
            addr_of_mut!((*at).reask).write(Default::default());
        }
    }

    /// Write the set columns of the row at `at` over the zero bytes of its peer's tables, which
    /// are tables of the policy holding no row, held to `limits`; the rows its peer writes lie in
    /// the session's pools, which the key arena it is handed after names.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, the bytes of its peer's tables
    /// are all zero, and nothing else reaches the row.
    #[inline(never)]
    pub unsafe fn write_set_over_zero(at: *mut Self, limits: &SessionLimits)
    where
        // The peer's tables are read as they lie only because zero bytes are a whole empty value
        // of them; a policy whose tables are not is refused here.
        PeerTables<P>: ZeroEmpty,
    {
        // SAFETY: the caller's contract; the peer's tables are whole as zero bytes (`ZeroEmpty`).
        unsafe {
            Self::write_unpeered(at);
            Self::peer_at(at).limit_to(limits);
        }
    }
}

impl<P: Storage, R: Default> FaceRow<P, R> {
    /// Give back what the row's peer wrote, in place: each table drops its rows back to the
    /// session's pools and keeps the rows it was lent, and nothing is left to retract. What a face whose
    /// departure is still to be told keeps of its row while its record keeps the place, and where
    /// an arena lends the rows of faces that come and go, the release of a face's tables.
    #[inline(never)]
    pub fn give_back(&mut self) {
        self.peer.forget_peer();
        self.retracting = false;
        self.loses_unseen = false;
        self.tells_as_asked = false;
        #[cfg(feature = "link-write-filter")]
        {
            self.write_filter = None;
        }
        self.dropped = DroppedLog::default();
        self.reask = Default::default();
    }
}

impl<P: Storage, R> FaceRow<P, R> {
    /// The peer's tables of the row at `at`, whose set columns are written though the face's
    /// number and life may not be: what a maker of the set and a region's walk reach before the
    /// face is made.
    ///
    /// # Safety
    /// `at` points at a row whose peer's tables are whole, which nothing else reaches while the
    /// tables handed back are.
    pub unsafe fn peer_at<'r>(at: *mut Self) -> &'r mut PeerTables<P> {
        // SAFETY: the caller's contract.
        unsafe { &mut *addr_of_mut!((*at).peer) }
    }

    /// The answer the face's session gives a query of its peer whose key its tables cannot
    /// resolve: the session's policy, held by the face from its link on.
    pub fn answer_unresolved_with(&mut self, value: crate::policy::QueryUnanswerableFinal) {
        self.peer.queries.set_unanswerable_final(value);
    }

    /// How the face's session reads which reply keys a query of its peer accepts: the dialect of
    /// the API the session was opened through, held by the face from its link on.
    pub fn read_reply_keys_in(&mut self, dialect: crate::reply_acceptance::ReplyKeyDialect) {
        self.peer.queries.set_reply_keys(dialect);
    }

    /// Read in the face's tables an id no declaration of its peer's names as `event`
    /// tells, where it is the receive's report of the face's link (`PeerTables::follow_link`).
    /// Each link the face is opened over reports its own after each handshake message, before any
    /// record, as the face's peer may differ from one link to the next.
    #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
    pub fn follow_link(&mut self, event: crate::driver_loop::IterationEvent<'_, '_>) {
        self.peer.follow_link(event);
    }

    /// Hold the face's aliases to no fewer than `aliases`: a group's face, whose members each
    /// declare their own keyexprs, past one peer's bound (`SubscriberPeer::hold_aliases_at_least`).
    pub fn hold_aliases_for(&mut self, aliases: usize) {
        self.peer.subscribers.hold_aliases_at_least(aliases);
    }
}

#[cfg(test)]
mod tests;
