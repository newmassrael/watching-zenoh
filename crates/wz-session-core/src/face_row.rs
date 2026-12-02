// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session half of a face's row: what the session keeps of one face under its one lock. The
//! face's number, the life of its link ([`UnicastLink`]), and the columns of what the face's peer
//! wrote and what the session asked of it: the peer's tables, how the face reads its peer's
//! Responses, whether the tokens its peer declared are still to be retracted, and the heads of the
//! chains of the session's get legs on the face ([`crate::get_legs::LegChain`]). The read half of
//! a face (the walk of a batch, the pump's due time, whether the face rests) is held under the
//! face's own read slot, apart from the session's lock, and is not here.
//!
//! A row is written where it lies, in two parts, and never moved: the peer's tables and the life's
//! machine make it many kilobytes. Its set columns come first, written by whichever form the
//! session's tables take their rows in ([`FaceRow::write_set_over_zero`] over zero bytes, then
//! [`FaceRow::lend_set_at`] where an arena lends the rows; [`FaceRow::count_set_at`] where they
//! are taken on use), and its number and life after, by the record that holds the row as the face
//! is made ([`FaceRow::write_face`]). A row is whole, and may be referenced, only once both are
//! written; before that only its peer's tables are reached, through the row's place
//! ([`FaceRow::peer_at`]). A region lays a row out at its open and its face is made later, so
//! the region's row is in that state between the two.

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use crate::bounded::{LaidOut, RegionLines, Storage, ZeroEmpty};
use crate::limits::SessionLimits;
use crate::link_life::{LinkRole, LinkTimes, UnicastLink};
use crate::peer_tables::{PeerTables, PEER_TABLE_LINES};

/// The lines a row's description holds, at most: its peer's tables' and the Finals owed to its
/// peer's queries.
pub const FACE_ROW_LINES: usize = PEER_TABLE_LINES + 1;

/// The session half of one face's row, its peer's tables of the storage policy `P`, its read of
/// its peer's Responses `R` and the heads of its chains of legs `G` (each `()` in a session that
/// asks no get). See the module.
pub struct FaceRow<P: Storage = crate::bounded::Profile, R = (), G = ()> {
    /// The face's number, for as long as the session holds the face.
    pub id: u64,
    /// Where the face's link stands: the one state of it the session keeps.
    pub life: UnicastLink,
    /// What the face's peer wrote and is owed.
    pub peer: PeerTables<P>,
    /// How the face reads its peer's Responses: its key gate and shared memory.
    pub replies: R,
    /// The face's link was lost and the tokens its peer declared are still to be retracted to the
    /// liveliness subscribers: they stay in `peer` until each `Delete` is taken, or until the
    /// face goes.
    pub retracting: bool,
    /// The heads of the chains of the session's get legs on the face, one for each relation of
    /// legs the session keeps.
    pub legs: G,
}

impl<P: Storage, R: Default, G: Default> FaceRow<P, R, G> {
    /// Write the set columns of the row at `at` but its peer's tables, each once, through a
    /// pointer to it: the read of its peer's Responses at its empty value, nothing being retracted,
    /// no leg in any chain.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it.
    unsafe fn write_unpeered(at: *mut Self) {
        // A column added to the row and not written here, by the peer's makers or by
        // `write_face` would be read uninitialised. This names every column with no `..`, so
        // adding one without naming it here (and so without writing it) does not compile.
        let _every_column_is_written = |row: &Self| {
            let Self {
                id: _,
                life: _,
                peer: _,
                replies: _,
                retracting: _,
                legs: _,
            } = row;
        };
        // SAFETY: the caller's contract; each column is written once through a pointer to it.
        unsafe {
            addr_of_mut!((*at).replies).write(R::default());
            addr_of_mut!((*at).retracting).write(false);
            addr_of_mut!((*at).legs).write(G::default());
        }
    }

    /// Write the set columns of the row at `at` over the zero bytes of its peer's tables, which
    /// are tables of the policy holding no row, held to `limits`; an arena's walk
    /// ([`Self::lend_set_at`]) or a region's hands them their rows after.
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

impl<P: Storage, R: Default, G: Default> FaceRow<P, R, G> {
    /// Give back what the row's peer wrote, in place: each table drops its rows back to the
    /// session's pools and keeps the rows it was lent, nothing is left to retract, and no leg is
    /// chained to the face, whose legs the session's relations let go of. What a face whose
    /// departure is still to be told keeps of its row while its record keeps the place, and where
    /// an arena lends the rows of faces that come and go, the release of a face's tables.
    #[inline(never)]
    pub fn give_back(&mut self) {
        self.peer.forget_peer();
        self.retracting = false;
        self.legs = G::default();
    }
}

impl<P: Storage, R, G> FaceRow<P, R, G> {
    /// The peer's tables of the row at `at`, whose set columns are written though its number and
    /// life may not be: what a maker of the set and a region's walk reach before the face is made.
    ///
    /// # Safety
    /// `at` points at a row whose peer's tables are whole, which nothing else reaches while the
    /// tables handed back are.
    pub unsafe fn peer_at<'r>(at: *mut Self) -> &'r mut PeerTables<P> {
        // SAFETY: the caller's contract.
        unsafe { &mut *addr_of_mut!((*at).peer) }
    }

    /// Write the number and the life of the face the row at `at` is made for: `id`, and a life
    /// of `role` over `endpoints` endpoints counted in `times`, `Idle`, built where it lies.
    /// With its set columns written, the row is whole after.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and nothing else reaches the
    /// row's number and life; what they held is overwritten without being dropped.
    // Out of line: each face's open inlined the life's build in its row.
    #[inline(never)]
    pub unsafe fn write_face(
        at: *mut Self,
        id: u64,
        times: LinkTimes,
        role: LinkRole,
        endpoints: usize,
    ) {
        // SAFETY: the caller's contract; the life is written whole by `init_in` (a
        // `MaybeUninit<T>` has the layout of `T`).
        unsafe {
            addr_of_mut!((*at).id).write(id);
            UnicastLink::init_in(
                &mut *addr_of_mut!((*at).life).cast::<MaybeUninit<UnicastLink>>(),
                times,
                role,
                endpoints,
            );
        }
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

    /// Read in the face's tables the key ids every node of the deployment shares: an id the peer
    /// never declared, and that no declaration of this session holds, is read on every plane. The
    /// dictionary is the session's, so each link the face is opened over installs the same one
    /// again.
    #[cfg(feature = "shared-key-ids")]
    pub fn read_shared_key_ids(&mut self, ids: crate::shared_key_ids::SharedKeyIds) {
        self.peer.subscribers.set_shared_key_ids(ids);
    }

    /// Hold the face's aliases to no fewer than `aliases`: a group's face, whose members each
    /// declare their own keyexprs. A face whose quota admits them already keeps it, as does a build
    /// whose limits keep the build's value alone; a table counted when it was made is counted up
    /// to them (`SubscriberPeer::hold_aliases_at_least`).
    pub fn hold_aliases_for(&mut self, aliases: usize) {
        if let Ok(quota) = crate::limits::MaxPeerKeyexprAliasesHeld::select(
            crate::limit_binding::Quota::at_most(aliases),
        ) {
            self.peer.subscribers.hold_aliases_at_least(quota);
        }
    }
}

impl<P: LaidOut, R, G> FaceRow<P, R, G> {
    /// The description of a row at `at`: its peer's tables' lines over their rows at `peer_rows`
    /// (a [`PeerTableRows`](crate::peer_tables::PeerTableRows) in a region) and, where the session
    /// answers its peer's queries, the line of their Finals over `finals_rows` (a
    /// [`FinalStageRows`](crate::reply_stage::FinalStageRows) in a region). A plan keeps no rows
    /// and lends each line the arena's next span, so it reads neither offset.
    pub const fn places(
        at: usize,
        peer_rows: usize,
        finals_rows: Option<usize>,
    ) -> RegionLines<FACE_ROW_LINES> {
        let peer = at.wrapping_add(core::mem::offset_of!(Self, peer));
        let lines = RegionLines::EMPTY.with(&PeerTables::<P>::places(peer, peer_rows), 0);
        match finals_rows {
            Some(rows) => lines.seq(PeerTables::<P>::finals_place(peer, rows)),
            None => lines,
        }
    }
}

impl<R, G> FaceRow<crate::bounded::Lent, R, G> {
    /// Lend the peer's tables of the row at `at`, written over zero bytes
    /// ([`Self::write_set_over_zero`]), their rows where they lie, from `arena`, by one walk of
    /// `lines`, the row's description ([`Self::places`] at `0`): `peer` rows of each, each
    /// table's keys kept in `keys`, the session's key arena; then the row its peer's side composes
    /// keys in. Refused when the arena has not the rows; the tables stay whole, with what was lent
    /// before the refusal.
    ///
    /// # Safety
    /// `at` points at a row whose peer's tables are whole and hold no row, reached by nothing
    /// else during the call; `lines` is the row's description from its start; `keys` is the
    /// session's, which outlives the row.
    pub unsafe fn lend_set_at<const L: usize>(
        at: core::ptr::NonNull<Self>,
        lines: &RegionLines<L>,
        arena: &mut crate::bounded::Arena,
        keys: crate::key_arena::KeySpace,
        peer: crate::peer_tables::PeerRows,
    ) -> Result<(), crate::bounded::LendRefused> {
        let mut lend = crate::bounded::TableLender::new(arena);
        // SAFETY: the caller's contract: each line names a table of the row's peer, which holds no
        // value, and states the bytes of its rows, and each key line a table's handle to the key
        // arena, which holds no key.
        unsafe {
            crate::key_arena::lend_region(at.cast::<u8>(), keys, lines, &peer.counts(), &mut lend);
        }
        lend.finish()?;
        // SAFETY: the caller's contract: the peer's tables are whole and reached by this alone.
        unsafe { Self::peer_at(at.as_ptr()) }
            .subscribers
            .lend_compose_row(arena)
    }
}

#[cfg(feature = "alloc")]
impl<R: Default, G: Default> FaceRow<crate::bounded::OnUse, R, G> {
    /// Write the set columns of the row at `at`, its peer's tables built where they lie and
    /// counted `peer` rows, each taking its memory at its first row, every key counted against
    /// `keys`, the session's key budget, held to `limits`.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and nothing else reaches the
    /// row; what its set columns held is overwritten without being dropped.
    #[inline(never)]
    pub unsafe fn count_set_at(
        at: *mut Self,
        keys: crate::on_use::BudgetKeys,
        peer: crate::peer_tables::PeerRows,
        limits: &SessionLimits,
    ) {
        // SAFETY: the caller's contract; the peer's tables are written whole by `init_in` (a
        // `MaybeUninit<T>` has the layout of `T`).
        let tables = unsafe {
            Self::write_unpeered(at);
            PeerTables::init_in(
                &mut *addr_of_mut!((*at).peer)
                    .cast::<MaybeUninit<PeerTables<crate::bounded::OnUse>>>(),
            )
        };
        tables.count_rows(keys, peer, limits);
    }
}

#[cfg(test)]
mod tests;
