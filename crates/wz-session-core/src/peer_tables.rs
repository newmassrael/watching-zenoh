// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Every table a PEER writes, or that is owed to ONE peer, for one session
//! (fixed-memory step S9a, decision Q7: per session).
//!
//! The application-layer observer holds what the APPLICATION registers
//! (subscribers, queryables, local tokens, the switchboard); one registration
//! serves every session, and the process holds it once. This holds the rest:
//!
//! - what the peer's wire ids NAME: its keyexpr aliases
//!   ([`crate::pubsub::SubscriberPeer`], bound by `MAX_PEER_KEYEXPR_ALIASES`) and
//!   the subscribers, queryables and tokens it declared to us
//!   ([`crate::declare::subscriber::RemoteSubscriberPeer`],
//!   [`crate::declare::queryable::RemoteQueryablePeer`],
//!   [`crate::declare::liveliness_subscriber::PeerTokens`], each
//!   bound by `MAX_REMOTE_DECLS`), each held to the value the creator of the
//!   session states ([`crate::peer_tables::PeerTables::limit_to`]);
//! - what it ASKED to be told, and what is staged back to it: its subscriber
//!   interests ([`crate::caps::MAX_INBOUND_SUB_INTERESTS`]) and the staged
//!   answers ([`crate::caps::MAX_PENDING_DECLARES`]), the interest answers of the
//!   liveliness plane (`TokenAnswers`);
//! - what its queries make us OWE it: the replies staged and the `Final`s that
//!   follow ([`crate::reply_stage::ReplyStage`],
//!   [`crate::caps::MAX_PENDING_REPLIES`]; the rows of the queries answered,
//!   [`crate::query_rows::FinalHolds`], [`crate::caps::MAX_PENDING_FINALS`]).
//!
//! # Why per session
//!
//! A wire id is scoped by the transport session it arrived on: two peers both
//! number their aliases, declarations and requests from 1, so one table keyed by
//! the bare id conflates two peers (the isolation tests of
//! `tests/bounded_heapless_backing.rs` drive the same id from two sessions).
//! And a table one peer can fill is a table every session shares the exhaustion
//! of; one table per session makes a flood the flooded session's own, which is
//! what the same tests prove. Each session's memory is then its slot's size, which
//! is what the deploy file's `limits` keys state.
//!
//! # What is not here
//!
//! The requester-side pending queries (`ReplyRegistry`) are written by the
//! APPLICATION (`z_get`) and only completed by a peer, so they are not a table a
//! peer fills; but the request ids they are keyed by are minted per session, so
//! two sessions' ids collide in one registry. That table moves when its sink type
//! does (the registry is generic over the application's reply sink); it is
//! bounded already ([`crate::caps::MAX_PENDING_QUERIES`]).

use crate::bounded::{
    Arena, LendRefused, Lent, Profile, Region, RegionLines, Static, Storage, ZeroEmpty,
};
use crate::declare::liveliness_subscriber::PeerTokens;
use crate::declare::queryable::RemoteQueryablePeer;
use crate::declare::subscriber::RemoteSubscriberPeer;
use crate::key_arena::{KeySpace, LentKeys};
use crate::pubsub::{SubscriberPeer, SubscriberPeerRows};
use crate::query::QueryPeer;
use crate::query_rows::FinalHolds;
use crate::reply_stage::ReplyStage;
#[cfg(feature = "peer-row-pools")]
use crate::row_pool::{Keyed, RowPool, RowSpace, SlotSpace};
use crate::session_tables::Presence;
use crate::table_view::{TableView, TableViewMut};
use core::mem::MaybeUninit;
use core::ptr::{self, addr_of_mut, NonNull};

#[cfg(feature = "liveliness-token")]
use crate::caps;
#[cfg(feature = "liveliness-token")]
use crate::declare::local_token::{DeclResponseItem, TokenAnswers};

/// The tables of one session's peer. See the module documentation.
///
/// The storage policy `P` is one choice for every table of the peer: the build's
/// [`Profile`] unless a caller names another, so `PeerTables` alone is the build's
/// tables and `PeerTables<Static>` / `PeerTables<Heap>` are the two policies side by
/// side in one build.
pub struct PeerTables<P: Storage = Profile> {
    /// The peer's keyexpr aliases, its subscriber interests and what is staged
    /// back to it ([`Self::subscribers()`]).
    pub(crate) subscribers: SubscriberPeer<P>,
    /// The subscribers the peer declared to us ([`Self::remote_subscribers()`]).
    pub(crate) remote_subscribers: RemoteSubscriberPeer<P>,
    /// The queryables the peer declared to us ([`Self::remote_queryables()`]).
    pub(crate) remote_queryables: RemoteQueryablePeer<P>,
    /// The liveliness tokens the peer declared to us ([`Self::tokens()`]).
    pub(crate) tokens: PeerTokens<P>,
    /// The replies a queryable staged for the peer's queries, where the policy keeps a stage of
    /// them ([`Storage::PeerStages`]).
    pub replies: PeerReplies<P>,
    /// The rows of the peer's queries, each held from its Request's arrival until the Final it
    /// owes leaves: the session's one table of the queries it answers, as the slot is the
    /// session's; where the policy keeps a stage of them ([`Storage::PeerStages`]).
    pub finals: PeerFinals<P>,
    /// What the peer's queries are judged by: who its link proved it to be, the session's answer
    /// to a key it cannot resolve, the bounds of its queries and the shared memory of their values.
    pub queries: QueryPeer,
    /// The answers to the peer's liveliness interests, staged until the next
    /// drain under their own bound, whole chains or none, and the chains refused.
    #[cfg(feature = "liveliness-token")]
    pub token_answers: TokenAnswers<P>,
    /// Where every table of the peer keeps its keys and the rows the peer writes by its own choice
    /// ([`Storage::Keys`]): the session's key arena on the lent and region policies. The set's one
    /// handle, lent to each table on every call that reaches its rows; it is changed only through
    /// [`Self::keep_keys_in`], which gives the rows lent through it back first.
    pub(crate) keys: P::Keys,
}

/// The stage of a peer's tables of the replies its queries are answered with: a [`ReplyStage`]
/// where the policy keeps one ([`Storage::PeerStages`]), and no byte on the region policy.
pub type PeerReplies<P> = <<P as Storage>::PeerStages as Presence>::Table<ReplyStage<P>>;

/// The stage of a peer's tables of the Finals its queries owe: a [`FinalHolds`] where the policy
/// keeps one ([`Storage::PeerStages`]), and no byte on the region policy.
pub type PeerFinals<P> = <<P as Storage>::PeerStages as Presence>::Table<FinalHolds<P>>;

// The region's face keeps neither stage, in no byte.
const _: () = assert!(
    core::mem::size_of::<PeerReplies<Region>>() == 0
        && core::mem::size_of::<PeerFinals<Region>>() == 0
);

/// The link generation a peer's queries are held under in its tables' rows
/// ([`PeerTables::finals`]): the tables are one session's, whose queries each end in the dispatch
/// that brought them, so no other link's queries share the rows.
pub const PEER_LINK: u64 = 1;

/// The rows the tables reach through the set's keys lie in the space the keys name, which no table
/// reaches without them: they are given back here, through them.
impl<P: Storage> Drop for PeerTables<P> {
    fn drop(&mut self) {
        self.release_rows();
    }
}

impl<P: Storage> Default for PeerTables<P> {
    fn default() -> Self {
        let mut place = MaybeUninit::uninit();
        Self::init_in(&mut place);
        // SAFETY: `init_in` wrote every field of the tables into `place`.
        unsafe { place.assume_init() }
    }
}

impl<P: Storage> PeerTables<P> {
    /// Count a declaration of `kind` refused before it reached the table of its kind (one a
    /// group member made past the ids it may hold of the kind), with that table's refusals, as
    /// one past the table's own room is counted.
    #[cfg(all(
        wz_lent_records,
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn count_refused(&mut self, kind: crate::declare::remote::DeclKind) {
        use crate::declare::remote::DeclKind;
        match kind {
            DeclKind::Subscriber => self.remote_subscribers.count_refused(&self.keys),
            DeclKind::Queryable => self.remote_queryables.count_refused(&self.keys),
            DeclKind::Token => self.tokens.count_refused(&self.keys),
        }
    }

    /// Empty tables, for a peer that has said nothing yet, written field by field into `place`,
    /// which is overwritten without dropping what it held: the single list of fields, which
    /// [`Default`] shares. Of the lent policy the tables have no rows until
    /// [`PeerTables::lend_rows`] lends them some where they lie.
    ///
    /// The tables keyed by the peer's ids are inline at the build's capacity, kilobytes each, so a
    /// set built as a value and moved into the place that keeps it passes through the frame of every
    /// function it is moved by. Not inlined: the largest value its own frame holds is one table.
    #[inline(never)]
    pub fn init_in(place: &mut MaybeUninit<Self>) -> &mut Self {
        let at = place.as_mut_ptr();
        // A field added to the tables and not written below would be read uninitialised. This
        // names every field with no `..`, so adding one without naming it here (and so without
        // writing it below) does not compile.
        let _every_field_is_written = |tables: &Self| {
            let Self {
                subscribers: _,
                remote_subscribers: _,
                remote_queryables: _,
                tokens: _,
                replies: _,
                finals: _,
                queries: _,
                #[cfg(feature = "liveliness-token")]
                    token_answers: _,
                keys: _,
            } = tables;
        };
        // Each gated statement opens with the path `ptr::write(`, not with the `addr_of_mut!`
        // macro, as `SlotObserverOf::init_in_place` says why.
        // SAFETY: `at` is valid for writes of a `Self`, and each field is written once through a
        // pointer to it; the list above names every field, so the tables are whole when they are
        // lent.
        unsafe {
            ptr::write(addr_of_mut!((*at).subscribers), SubscriberPeer::default());
            ptr::write(
                addr_of_mut!((*at).remote_subscribers),
                RemoteSubscriberPeer::default(),
            );
            ptr::write(
                addr_of_mut!((*at).remote_queryables),
                RemoteQueryablePeer::default(),
            );
            ptr::write(addr_of_mut!((*at).tokens), PeerTokens::default());
            ptr::write(
                addr_of_mut!((*at).replies),
                <P::PeerStages as Presence>::empty::<ReplyStage<P>>(),
            );
            ptr::write(
                addr_of_mut!((*at).finals),
                <P::PeerStages as Presence>::empty::<FinalHolds<P>>(),
            );
            ptr::write(addr_of_mut!((*at).queries), QueryPeer::new());
            #[cfg(feature = "liveliness-token")]
            ptr::write(addr_of_mut!((*at).token_answers), TokenAnswers::default());
            ptr::write(addr_of_mut!((*at).keys), P::Keys::default());
            &mut *at
        }
    }
}

/// The set's tables lent at once, each that keeps rows with the set's key handle: what a caller
/// that writes one table while it reads another is lent ([`PeerTables::views_mut`]).
pub struct PeerTablesMut<'a, P: Storage = Profile> {
    /// The peer's keyexpr aliases, its subscriber interests and what is staged back to it.
    pub subscribers: TableViewMut<'a, SubscriberPeer<P>>,
    /// The subscribers the peer declared to us.
    pub remote_subscribers: TableViewMut<'a, RemoteSubscriberPeer<P>>,
    /// The queryables the peer declared to us.
    pub remote_queryables: TableViewMut<'a, RemoteQueryablePeer<P>>,
    /// The liveliness tokens the peer declared to us.
    pub tokens: TableViewMut<'a, PeerTokens<P>>,
    /// The replies staged for the peer's queries ([`PeerTables::replies`]).
    pub replies: &'a mut PeerReplies<P>,
    /// The rows of the peer's queries ([`PeerTables::finals`]).
    pub finals: &'a mut PeerFinals<P>,
    /// What the peer's queries are judged by ([`PeerTables::queries`]).
    pub queries: &'a mut QueryPeer,
    /// The answers to the peer's liveliness interests ([`PeerTables::token_answers`]).
    #[cfg(feature = "liveliness-token")]
    pub token_answers: &'a mut TokenAnswers<P>,
}

/// A table that keeps rows is reached only through the set, paired with the set's one key handle:
/// no caller lends it another set's handle, nor moves it out from under its own.
impl<P: Storage> PeerTables<P> {
    /// The peer's keyexpr aliases, its subscriber interests and what is staged back to it, lent the
    /// set's key handle.
    ///
    /// ```
    /// use wz_session_core::peer_tables::PeerTables;
    ///
    /// let mut peers: PeerTables = PeerTables::default();
    /// assert_eq!(peers.subscribers().alias_count(), 0);
    /// peers.subscribers_mut().forget_interests();
    /// ```
    ///
    /// A table is not lent a handle of the caller's choice:
    ///
    /// ```compile_fail
    /// use wz_session_core::peer_tables::PeerTables;
    ///
    /// let (one, other): (PeerTables, PeerTables) = (PeerTables::default(), PeerTables::default());
    /// let _ = one.subscribers.alias_count(&other.keys);
    /// ```
    ///
    /// nor paired with one by hand:
    ///
    /// ```compile_fail
    /// use wz_session_core::peer_tables::PeerTables;
    /// use wz_session_core::table_view::TableView;
    ///
    /// let (one, other): (PeerTables, PeerTables) = (PeerTables::default(), PeerTables::default());
    /// let _ = TableView::new(one.subscribers().table(), other.keys());
    /// ```
    ///
    /// nor moved into another set, whose handle would then be lent it:
    ///
    /// ```compile_fail
    /// use wz_session_core::peer_tables::PeerTables;
    ///
    /// let (mut one, mut other): (PeerTables, PeerTables) =
    ///     (PeerTables::default(), PeerTables::default());
    /// core::mem::swap(&mut *one.subscribers_mut(), &mut *other.subscribers_mut());
    /// ```
    pub fn subscribers(&self) -> TableView<'_, SubscriberPeer<P>> {
        TableView::new(&self.subscribers, &self.keys)
    }

    /// [`Self::subscribers()`], to write.
    pub fn subscribers_mut(&mut self) -> TableViewMut<'_, SubscriberPeer<P>> {
        TableViewMut::new(&mut self.subscribers, &self.keys)
    }

    /// The subscribers the peer declared to us, lent the set's key handle.
    pub fn remote_subscribers(&self) -> TableView<'_, RemoteSubscriberPeer<P>> {
        TableView::new(&self.remote_subscribers, &self.keys)
    }

    /// [`Self::remote_subscribers()`], to write.
    pub fn remote_subscribers_mut(&mut self) -> TableViewMut<'_, RemoteSubscriberPeer<P>> {
        TableViewMut::new(&mut self.remote_subscribers, &self.keys)
    }

    /// The queryables the peer declared to us, lent the set's key handle.
    pub fn remote_queryables(&self) -> TableView<'_, RemoteQueryablePeer<P>> {
        TableView::new(&self.remote_queryables, &self.keys)
    }

    /// [`Self::remote_queryables()`], to write.
    pub fn remote_queryables_mut(&mut self) -> TableViewMut<'_, RemoteQueryablePeer<P>> {
        TableViewMut::new(&mut self.remote_queryables, &self.keys)
    }

    /// The liveliness tokens the peer declared to us, lent the set's key handle.
    pub fn tokens(&self) -> TableView<'_, PeerTokens<P>> {
        TableView::new(&self.tokens, &self.keys)
    }

    /// [`Self::tokens()`], to write.
    pub fn tokens_mut(&mut self) -> TableViewMut<'_, PeerTokens<P>> {
        TableViewMut::new(&mut self.tokens, &self.keys)
    }

    /// The set's one key handle, to read what it holds: no table is lent it from here.
    pub fn keys(&self) -> &P::Keys {
        &self.keys
    }

    /// Every table of the set at once, each that keeps rows lent the set's key handle.
    pub fn views_mut(&mut self) -> PeerTablesMut<'_, P> {
        PeerTablesMut {
            subscribers: TableViewMut::new(&mut self.subscribers, &self.keys),
            remote_subscribers: TableViewMut::new(&mut self.remote_subscribers, &self.keys),
            remote_queryables: TableViewMut::new(&mut self.remote_queryables, &self.keys),
            tokens: TableViewMut::new(&mut self.tokens, &self.keys),
            replies: &mut self.replies,
            finals: &mut self.finals,
            queries: &mut self.queries,
            #[cfg(feature = "liveliness-token")]
            token_answers: &mut self.token_answers,
        }
    }
}

#[cfg(feature = "link-sets")]
impl<P: Storage> PeerTables<P> {
    /// Say which link this face came in on: the rows of an application half that several faces
    /// share are reached through it, and told to it, by their links
    /// ([`crate::link_restriction::RowLinks::admits`]).
    pub fn set_face_link(&mut self, face: crate::link_restriction::FaceLink) {
        self.subscribers.set_face_link(face);
        self.queries.set_face_link(face);
        self.tokens.set_face_link(face);
        #[cfg(feature = "liveliness-token")]
        self.token_answers.set_face_link(face);
    }
}

impl<P: Storage> PeerTables<P> {
    /// The link this face came in on, as its peer's sides were told it
    /// (`Self::set_face_link`): [`crate::link_restriction::FaceLink::UNNAMED`] until it is said,
    /// and in a build that keeps no link.
    pub const fn face_link(&self) -> crate::link_restriction::FaceLink {
        self.subscribers.face_link()
    }
}

#[cfg(feature = "shared-application-half")]
impl<P: Storage> PeerTables<P> {
    /// Give the peer's declarations a vote of their own in the matching watches of the shared
    /// half, apart from every other face's peer.
    #[cfg(feature = "session-matching")]
    pub(crate) fn vote_apart(&mut self) {
        self.remote_subscribers.vote_apart();
        self.remote_queryables.vote_apart();
    }
}

impl PeerTables<Static> {
    /// Empty tables of the static policy, for a peer that has said nothing yet.
    /// `const`, so a session slot that holds them can be a `static`.
    pub const fn new_static() -> Self {
        Self::static_with(
            ReplyStage::new_static(),
            FinalHolds::new_static(),
            QueryPeer::new(),
        )
    }

    /// [`Self::new_static`] held to no bound until the session opened over them states its own
    /// ([`Self::limit_to`]): all zero bytes, so a session slot in a `static` that holds them is
    /// `.bss` and not `.data`, and is the value a slot table taken zeroed from a heap holds.
    pub const fn unstated_static() -> Self {
        Self::static_with(
            ReplyStage::unstated_static(),
            FinalHolds::unstated_static(),
            QueryPeer::unstated(),
        )
    }

    /// Empty tables of the static policy, whose stages and query side are `replies`, `finals`
    /// and `queries`.
    const fn static_with(
        replies: ReplyStage<Static>,
        finals: FinalHolds<Static>,
        queries: QueryPeer,
    ) -> Self {
        Self {
            subscribers: SubscriberPeer::new_static(),
            remote_subscribers: RemoteSubscriberPeer::new_static(),
            remote_queryables: RemoteQueryablePeer::new_static(),
            tokens: PeerTokens::new_static(),
            replies,
            finals,
            queries,
            #[cfg(feature = "liveliness-token")]
            token_answers: TokenAnswers::new_static(),
            keys: crate::bounded::InlineKeys,
        }
    }
}

/// How many rows each table of [`PeerTables`] of the lent policy is lent ([`PeerTables::lent`]):
/// the values of their limits the session's open resolved. What the peer writes by its own
/// choice (its aliases, its declarations, its interests) is not lent to each face: its rows lie in
/// the session's pools ([`lend_peer_pools`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeerRows {
    /// The answers staged back to the peer's interests (`MAX_PENDING_DECLARES`): the subscriber
    /// plane's staging and, with `liveliness-token`, the liveliness plane's, each this many.
    pub pending_declares: usize,
    /// The replies staged for the peer's queries (`MAX_PENDING_REPLIES`).
    pub replies: usize,
    /// The bytes the staged replies' keys and payloads lie in (`ReplyStage::area_bytes` of the
    /// replies, their payload bound and their key bound).
    pub reply_bytes: usize,
    /// The `Final`s owed to the peer's queries (`MAX_PENDING_FINALS`).
    pub finals: usize,
}

// SAFETY: every table of a policy whose peer's tables are empty at zero bytes (`ZeroTables`) is
// `ZeroEmpty` (the peer's side, its remote declarations, its tokens; the reply and final stages,
// of a `ZeroSeqs` policy, or no byte where the policy keeps none; the query side) and holds no value at all zero bytes; the liveliness
// staging is `ZeroEmpty` as the final stage is.
unsafe impl<P: crate::bounded::ZeroTables> ZeroEmpty for PeerTables<P> {}

/// The lines a description holds for one [`PeerTables`] in its own lines ([`PeerTables::places`]),
/// at most: the side's staging and the liveliness staging; and the tables' one key arena handle.
pub const PEER_TABLE_LINES: usize = 3;

/// The lines a plan lends one [`PeerTables`] of the lent policy, at most: its own lines and the
/// reply and final stages' three ([`PeerTables::replies_places`], [`PeerTables::finals_place`]).
pub const LENT_PEER_TABLE_LINES: usize = PEER_TABLE_LINES + 3;

/// The rows of a [`PeerTables`] of the region policy every region lays out beside the tables: the
/// stagings of the answers to the peer's interests, at the build's bound, which the set lends them
/// ([`PeerTables::lend_rows`]). What the peer writes by
/// its own choice is inline in the tables, at its bounds. The tables keep no reply or final stage
/// ([`Storage::PeerStages`]).
pub struct PeerTableRows {
    subscribers: SubscriberPeerRows,
    #[cfg(feature = "liveliness-token")]
    token_answers: [MaybeUninit<DeclResponseItem>; caps::MAX_PENDING_DECLARES],
}

// SAFETY: each field is rows of `MaybeUninit` (`ZeroEmpty`), holding no value until placed.
unsafe impl ZeroEmpty for PeerTableRows {}

impl PeerRows {
    /// The counts the lines of the tables' description are lent ([`PeerTables::lend_rows`]).
    pub const fn counts(&self) -> crate::bounded::RowCounts {
        crate::bounded::RowCounts::NONE
            .with(
                crate::bounded::RowCount::PendingDeclares,
                self.pending_declares,
            )
            .with(crate::bounded::RowCount::Replies, self.replies)
            .with(crate::bounded::RowCount::ReplyBytes, self.reply_bytes)
            .with(crate::bounded::RowCount::Finals, self.finals)
    }
}

impl<P: crate::bounded::LaidOut> PeerTables<P> {
    /// The description of tables at `at` and their rows, a [`PeerTableRows`], at `rows`: a line
    /// for each staging of an interest's answers the build keeps, each lent the answers staged for
    /// a face's peer by a plan (`RowCount::PendingDeclares`), the lent policy's, and the tables'
    /// handles to the key arena: what a plan walks to lend a peer its tables
    /// ([`FaceRow::lend_set_at`](crate::face_row::FaceRow::lend_set_at)). On the region policy the
    /// handles alone, which no open walks: the set lends the stagings their rows and the tables
    /// the key arena itself ([`PeerTables::lend_rows`], [`PeerTables::keep_keys_in`]). The bounds
    /// are stated after ([`Self::limit_to`]), zero bounds refusing everything until then.
    pub const fn places(at: usize, rows: usize) -> RegionLines<PEER_TABLE_LINES> {
        let lines = RegionLines::EMPTY.with(
            &SubscriberPeer::<P>::places(
                at.wrapping_add(core::mem::offset_of!(Self, subscribers)),
                rows.wrapping_add(core::mem::offset_of!(PeerTableRows, subscribers)),
            ),
            0,
        );
        let lines = lines.keys_at(at.wrapping_add(core::mem::offset_of!(Self, keys)));
        // A staging that keeps the place of its rows (the region policy's) has no line.
        #[cfg(feature = "liveliness-token")]
        let lines = if P::ROWS_LENT_BY_SET {
            lines
        } else {
            lines.seq(
                TokenAnswers::<P>::place(
                    at.wrapping_add(core::mem::offset_of!(Self, token_answers)),
                    rows.wrapping_add(core::mem::offset_of!(PeerTableRows, token_answers)),
                )
                .counted(crate::bounded::RowCount::PendingDeclares),
            )
        };
        lines
    }

    /// The lines that place the reply stage's rows and bytes, the tables at `at` and its rows at
    /// `rows`: for every plan. A policy whose peer's tables keep no stage ([`Storage::PeerStages`],
    /// the region's) has none, and stops the build that asks for them.
    pub const fn replies_places(at: usize, rows: usize) -> [crate::bounded::SeqPlace; 2] {
        assert!(
            <P::PeerStages as Presence>::KEPT,
            "a policy whose peer's tables keep no stage has no line of one"
        );
        ReplyStage::<P>::places(at.wrapping_add(core::mem::offset_of!(Self, replies)), rows)
    }

    /// The line that places the rows of the queries answered, the tables at `at` and its rows at
    /// `rows`: for every plan. A policy whose peer's tables keep no stage ([`Storage::PeerStages`],
    /// the region's) has none, and stops the build that asks for it.
    pub const fn finals_place(at: usize, rows: usize) -> crate::bounded::SeqPlace {
        assert!(
            <P::PeerStages as Presence>::KEPT,
            "a policy whose peer's tables keep no stage has no line of one"
        );
        FinalHolds::<P>::place(at.wrapping_add(core::mem::offset_of!(Self, finals)), rows)
    }
}

impl PeerTables<Region> {
    /// Lend the tables' stagings their rows at `rows`, the tables' [`PeerTableRows`], for good:
    /// what the set does once the tables are where they stay.
    ///
    /// # Safety
    /// `rows` is derived from the pointer to the block the rows lie in, not from a reference to
    /// the tables or to anything that holds them; the rows are aligned, hold no value the stagings
    /// count, are reached by nothing but these tables, and neither move nor are given back while
    /// the tables live.
    pub unsafe fn lend_rows(&mut self, rows: NonNull<PeerTableRows>) {
        let at = rows.as_ptr();
        // SAFETY: the caller's contract; each staging's rows are a field of the tables' rows, so
        // a pointer to one is not null and keeps the block's provenance.
        unsafe {
            self.subscribers
                .lend_rows(NonNull::new_unchecked(addr_of_mut!((*at).subscribers)));
            #[cfg(feature = "liveliness-token")]
            self.token_answers
                .lend_rows(NonNull::new_unchecked(addr_of_mut!((*at).token_answers)));
        }
    }
}

impl PeerTables<Lent> {
    /// The description of tables of the lent policy, the region's of the same tables and stages:
    /// the lines [`Self::lend_rows`] lends and [`Self::arena_bytes`] counts, from the tables'
    /// start.
    const LINES: RegionLines<LENT_PEER_TABLE_LINES> = RegionLines::EMPTY
        .with(&Self::places(0, 0), 0)
        .seqs(&Self::replies_places(0, 0))
        .seq(Self::finals_place(0, 0));

    /// Empty tables, for a peer that has said nothing yet, the rows of each table `rows` states
    /// lent from `arena`, the keys of every row kept in `keys`, the session's key arena, which
    /// names the session's pools the rows the peer writes by its own choice lie in, held to
    /// `limits` as [`PeerTables::limit_to`] holds them. Refused when a table is over the build's
    /// capacity or the arena has not the room, the rows lent so far going back with the arena.
    pub fn lent(
        arena: &mut Arena,
        keys: KeySpace,
        rows: PeerRows,
        limits: &crate::limits::SessionLimits,
    ) -> Result<Self, LendRefused> {
        let mut tables = Self::default();
        tables.lend_rows(arena, keys, rows, limits)?;
        Ok(tables)
    }

    /// Lend tables of no rows ([`PeerTables::init_in`]) the rows `rows` states from `arena`,
    /// where they lie, hand them `keys` to keep their rows' keys in, whose directory names the
    /// pools what the peer writes lies in, and hold them to `limits`: what [`Self::lent`] makes,
    /// without the tables being a value of their own. The stagings are lent by the tables' description, in its order
    /// (the side's, the liveliness plane's, the reply and the final stages'), then the row the side
    /// composes keys in, which a region keeps inline; the arena is laid out as its plan
    /// ([`Self::arena_bytes`]) counts it. Refused as `lent` is; the tables stay whole, those lent
    /// before the refusal holding their rows, which go back with the arena.
    pub fn lend_rows(
        &mut self,
        arena: &mut Arena,
        keys: KeySpace,
        rows: PeerRows,
        limits: &crate::limits::SessionLimits,
    ) -> Result<(), LendRefused> {
        self.keep_keys_in(LentKeys::from(keys));
        let mut lend = crate::bounded::TableLender::new(arena);
        // SAFETY: the description is this type's: each line names a staging of these tables, which
        // holds no value (tables of no rows, `init_in`), and states the bytes of its rows
        // (`SeqPlace::of`); the tables are reached by nothing else during the call.
        unsafe {
            crate::bounded::lend_seqs(
                core::ptr::NonNull::from(&mut *self).cast::<u8>(),
                Self::LINES.seq_lines(),
                &rows.counts(),
                &mut lend,
            );
        }
        lend.finish()?;
        self.subscribers.lend_compose_row(arena)?;
        self.limit_to(limits);
        Ok(())
    }

    /// The bytes of an arena [`Self::lent`] takes for `rows`: its description's lines summed and
    /// the side's row to compose keys in. `None` past the address space.
    pub const fn arena_bytes(rows: PeerRows) -> Option<usize> {
        match (
            crate::bounded::seq_bytes(Self::LINES.seq_lines(), &rows.counts()),
            SubscriberPeer::<Lent>::compose_bytes(),
        ) {
            (Some(lines), Some(compose)) => lines.checked_add(compose),
            _ => None,
        }
    }
}

#[cfg(feature = "alloc")]
impl PeerTables<crate::bounded::OnUse> {
    /// Empty tables, for a peer that has said nothing yet, each of at most the rows `rows` states,
    /// under the build's bound, none taking memory until its first row; the keys of every row
    /// counted against `keys`, the session's key budget; held to `limits` as
    /// [`PeerTables::limit_to`] holds them. What the peer writes by its own choice (its aliases,
    /// its declarations, their repeats, its interests) takes its rows at its first value too, each
    /// a row of its kind of the session's bounds that `keys` holds, so there is no pool to hand
    /// them. Nothing is taken, so nothing is refused here: a row past a table's count, or one the
    /// allocator or the budget has no room for, is refused when the peer asks for it.
    pub fn counted(
        keys: crate::on_use::BudgetKeys,
        rows: PeerRows,
        limits: &crate::limits::SessionLimits,
    ) -> Self {
        let mut tables = Self::default();
        tables.count_rows(keys, rows, limits);
        tables
    }

    /// Count tables of no rows ([`PeerTables::init_in`]) the rows `rows` states where they lie,
    /// hand them `keys` to count their rows' keys against and hold them to `limits`: what
    /// [`Self::counted`] makes, without the tables being a value of their own. A staging that held
    /// answers is emptied.
    pub fn count_rows(
        &mut self,
        keys: crate::on_use::BudgetKeys,
        rows: PeerRows,
        limits: &crate::limits::SessionLimits,
    ) {
        self.keep_keys_in(keys);
        self.subscribers.count_rows(rows.pending_declares);
        self.replies = ReplyStage::counted(rows.replies, rows.reply_bytes);
        self.finals = FinalHolds::over(crate::bounded::BoundedVec::counted(rows.finals));
        #[cfg(feature = "liveliness-token")]
        self.token_answers.count_rows(rows.pending_declares);
        self.limit_to(limits);
    }
}

/// Whether this build's lent tables keep what a peer writes in pools a session's faces share
/// (`peer-row-pools`): an engine that lends no pool where it is off reads this as a constant, so
/// the code that sizes and lends them is not in its text.
pub const SHARES_ROWS: bool = cfg!(feature = "peer-row-pools");

/// Whether this build's pools keep the rows of a peer's subscriber interests (`interest-future`,
/// beside `declare-subscriber` and `peer-row-pools`): a build that keeps no peer's Interest keeps
/// none and [`lend_peer_pools`] lends them no pool, so an engine that lays its arena out by this
/// constant lays out no area of them.
pub const KEEPS_INTEREST_ROWS: bool = cfg!(all(
    feature = "declare-subscriber",
    feature = "interest-future",
    feature = "peer-row-pools"
));

/// How many rows each kind of what the peers of one session write by their own choice is lent
/// ([`lend_peer_pools`]): one pool of each kind, which every face of the session shares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeerPoolRows {
    /// The peers' keyexpr aliases (`SESSION_MAX_PEER_KEYEXPR_ALIASES`).
    pub aliases: usize,
    /// The peers' declarations of one kind (`SESSION_MAX_REMOTE_DECLS`): the subscribers, the
    /// queryables and the tokens each this many, and with `alloc` the repeats of the subscribers
    /// and of the queryables each this many, as a repeat is an id its kind's table holds.
    pub remote_decls: usize,
    /// The peers' subscriber interests (`SESSION_MAX_INBOUND_SUB_INTERESTS`); none in a build
    /// without `interest-future`.
    pub interests: usize,
}

/// The kind of row of a table keyed by a peer's ids whose value is a key's place.
#[cfg(feature = "peer-row-pools")]
type KeyKind = Keyed<crate::key_arena::KeyRef>;

/// The kind of row of the peer's subscribers, of its queryables and of its tokens.
#[cfg(feature = "peer-row-pools")]
type DeclarationKind = Keyed<crate::id_map::PeerDeclaration<Lent>>;

/// The kind of row of the repeats of the peer's subscribers or queryables: a table of the peer's
/// ids ([`crate::id_map::IdAliases`]), each bound to the id the application was told.
#[cfg(all(feature = "alloc", feature = "peer-row-pools"))]
type RepeatKind = Keyed<u64>;

impl PeerPoolRows {
    /// The bytes the aliases' pool takes in an arena: none without `peer-row-pools`, whose tables
    /// keep their rows inline. `None` past the most rows a pool names, or the address space.
    pub const fn alias_bytes(&self) -> Option<usize> {
        #[cfg(feature = "peer-row-pools")]
        {
            RowSpace::<KeyKind>::pool_bytes(self.aliases)
        }
        #[cfg(not(feature = "peer-row-pools"))]
        {
            Some(0)
        }
    }

    /// The bytes the declarations' pools take in an arena: the subscribers', the queryables', the
    /// tokens' and, with `alloc`, the repeats'. `None` past the most rows a pool names, or the
    /// address space. No bytes without `peer-row-pools`.
    pub const fn decl_bytes(&self) -> Option<usize> {
        #[cfg(feature = "peer-row-pools")]
        {
            let rows = self.remote_decls;
            #[cfg(feature = "alloc")]
            let repeats = match RowSpace::<RepeatKind>::pool_bytes(rows) {
                Some(each) => each.checked_mul(2),
                None => None,
            };
            #[cfg(not(feature = "alloc"))]
            let repeats = Some(0);
            sum_spans(&[
                RowSpace::<DeclarationKind>::pool_bytes(rows),
                RowSpace::<DeclarationKind>::pool_bytes(rows),
                RowSpace::<DeclarationKind>::pool_bytes(rows),
                repeats,
            ])
        }
        #[cfg(not(feature = "peer-row-pools"))]
        {
            Some(0)
        }
    }

    /// The bytes the interests' pool takes in an arena: none without `interest-future` or
    /// `peer-row-pools`. `None` past the most rows a pool names, or the address space.
    pub const fn interest_bytes(&self) -> Option<usize> {
        #[cfg(all(
            feature = "declare-subscriber",
            feature = "interest-future",
            feature = "peer-row-pools"
        ))]
        {
            crate::pubsub::interest_pool_bytes(self.interests)
        }
        #[cfg(not(all(
            feature = "declare-subscriber",
            feature = "interest-future",
            feature = "peer-row-pools"
        )))]
        {
            Some(0)
        }
    }

    /// The bytes the session's directory of where these rows lie takes in an arena: one span, held
    /// once for the session; none without `peer-row-pools`.
    pub const fn directory_bytes(&self) -> Option<usize> {
        #[cfg(feature = "peer-row-pools")]
        {
            Arena::span(core::mem::size_of::<PeerSpaces>())
        }
        #[cfg(not(feature = "peer-row-pools"))]
        {
            Some(0)
        }
    }

    /// The bytes an arena [`lend_peer_pools`] takes for these rows and their directory. `None`
    /// past the most rows a pool names, or the address space.
    pub const fn arena_bytes(&self) -> Option<usize> {
        sum_spans(&[
            self.alias_bytes(),
            self.decl_bytes(),
            self.interest_bytes(),
            self.directory_bytes(),
        ])
    }
}

/// Which of a face's tables a peer writes a table is (the row layer's, [`crate::row_pool::PeerSlot`]).
pub use crate::row_pool::PeerSlot;

/// Where the rows of every kind the peers of a session write lie: the session's directory of its
/// pools, written in its arena once, at its open ([`lend_peer_pools`]), and reached through the
/// session's key arena ([`KeySpace`]), the handle every table of a face that a peer writes already
/// holds. So a table names its rows by index alone and neither it nor its face holds where they
/// lie: its owner lends it that for each operation (`crate::row_pool::lent_space`). Every face's
/// tables, a session of one face's among them, take rows of these pools: one form of the relation.
#[cfg(feature = "peer-row-pools")]
pub(crate) struct PeerSpaces {
    /// Each slot's rows and the shape they were laid out for, at the slot's place
    /// ([`PeerSlot::index`]); no rows for a slot the build keeps none of.
    slots: [SlotSpace; PeerSlot::COUNT],
}

#[cfg(feature = "peer-row-pools")]
impl PeerSpaces {
    /// The rows of `slot`.
    pub(crate) fn slot(&self, slot: PeerSlot) -> Option<&SlotSpace> {
        self.slots.get(slot.index())
    }

    /// What the pool of `slot` holds now; nothing for a slot the build keeps none of.
    fn counts_of(&self, slot: PeerSlot) -> crate::slot_map::ChainCounts {
        self.slot(slot).map(SlotSpace::counts).unwrap_or_default()
    }

    /// What each pool holds now.
    fn counts(&self) -> PeerPoolCounts {
        PeerPoolCounts {
            aliases: self.counts_of(PeerSlot::Aliases),
            subscribers: self.counts_of(PeerSlot::Subscribers),
            queryables: self.counts_of(PeerSlot::Queryables),
            tokens: self.counts_of(PeerSlot::Tokens),
            sub_repeats: self.counts_of(PeerSlot::SubRepeats),
            queryable_repeats: self.counts_of(PeerSlot::QueryableRepeats),
            interests: self.counts_of(PeerSlot::Interests),
        }
    }
}

/// What each pool a session lent its peers' rows in holds now ([`peer_pool_counts`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeerPoolCounts {
    /// The peers' aliases.
    pub aliases: crate::slot_map::ChainCounts,
    /// The peers' subscribers.
    pub subscribers: crate::slot_map::ChainCounts,
    /// The peers' queryables.
    pub queryables: crate::slot_map::ChainCounts,
    /// The peers' tokens.
    pub tokens: crate::slot_map::ChainCounts,
    /// The repeats of the peers' subscribers; nothing without `alloc`.
    pub sub_repeats: crate::slot_map::ChainCounts,
    /// The repeats of the peers' queryables; nothing without `alloc`.
    pub queryable_repeats: crate::slot_map::ChainCounts,
    /// The peers' subscriber interests; nothing without `interest-future`.
    pub interests: crate::slot_map::ChainCounts,
}

/// Lend the pools `rows` states from `arena`, in the order [`PeerPoolRows::arena_bytes`] counts
/// them (the aliases', the declarations' and the interests'), then the directory of where they lie,
/// which `keys`, the session's key arena, names from then on: what every table of every face
/// reaches its rows through. Refused, what was lent so far going back with the arena, when the
/// arena has not the room or a count is past what a pool names. Nothing to lend without
/// `peer-row-pools`, whose tables keep what the peers write inline.
#[cfg(feature = "peer-row-pools")]
pub fn lend_peer_pools(
    arena: &mut Arena,
    keys: KeySpace,
    rows: PeerPoolRows,
) -> Result<(), LendRefused> {
    let decls = rows.remote_decls;
    // Each pool is lent in the order `PeerPoolRows::arena_bytes` counts it, and the directory holds
    // each at its slot's place, the places in the slots' order.
    const {
        assert!(
            PeerSlot::Aliases.index() == 0
                && PeerSlot::Subscribers.index() == 1
                && PeerSlot::Queryables.index() == 2
                && PeerSlot::Tokens.index() == 3
                && PeerSlot::SubRepeats.index() == 4
                && PeerSlot::QueryableRepeats.index() == 5
                && PeerSlot::Interests.index() == 6
                && PeerSlot::COUNT == 7,
            "the directory's places are the slots' order"
        )
    };
    let aliases = SlotSpace::of(RowPool::<KeyKind>::lent(arena, rows.aliases)?);
    let subscribers = SlotSpace::of(RowPool::<DeclarationKind>::lent(arena, decls)?);
    let queryables = SlotSpace::of(RowPool::<DeclarationKind>::lent(arena, decls)?);
    let tokens = SlotSpace::of(RowPool::<DeclarationKind>::lent(arena, decls)?);
    #[cfg(feature = "alloc")]
    let (sub_repeats, queryable_repeats) = (
        SlotSpace::of(RowPool::<RepeatKind>::lent(arena, decls)?),
        SlotSpace::of(RowPool::<RepeatKind>::lent(arena, decls)?),
    );
    #[cfg(not(feature = "alloc"))]
    let (sub_repeats, queryable_repeats) = (SlotSpace::NONE, SlotSpace::NONE);
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    let interests = crate::pubsub::lend_interests(arena, rows.interests)?;
    #[cfg(not(all(feature = "declare-subscriber", feature = "interest-future")))]
    let interests = SlotSpace::NONE;
    let spaces = PeerSpaces {
        slots: [
            aliases,
            subscribers,
            queryables,
            tokens,
            sub_repeats,
            queryable_repeats,
            interests,
        ],
    };
    let at = arena
        .lend_span(Some(core::mem::size_of::<PeerSpaces>()))?
        .cast::<PeerSpaces>();
    const {
        assert!(
            core::mem::align_of::<PeerSpaces>() <= crate::bounded::ARENA_ALIGN,
            "the directory asks for more alignment than an arena's spans start on"
        )
    };
    // SAFETY: the span is the arena's next, aligned to `ARENA_ALIGN` (at least the directory's,
    // checked above), as long as a directory and lent to nothing before; it lives as long as the
    // arena's memory, which outlives every key arena and table made from it (`Arena::over`).
    unsafe {
        at.as_ptr().write(spaces);
        keys.keep_peer_rows(at);
    }
    Ok(())
}

/// Nothing to lend: a build without `peer-row-pools` keeps what the peers write inline in each
/// face's tables.
#[cfg(not(feature = "peer-row-pools"))]
pub fn lend_peer_pools(
    arena: &mut Arena,
    keys: KeySpace,
    rows: PeerPoolRows,
) -> Result<(), LendRefused> {
    let _ = (arena, keys, rows);
    Ok(())
}

/// What each pool `keys`, a session's key arena, names holds now; `None` where the session lent
/// none ([`lend_peer_pools`]).
#[cfg(feature = "peer-row-pools")]
pub fn peer_pool_counts(keys: KeySpace) -> Option<PeerPoolCounts> {
    keys.peer_rows(PeerSpaces::counts)
}

/// No pools: a build without `peer-row-pools` keeps what the peers write inline.
#[cfg(not(feature = "peer-row-pools"))]
pub fn peer_pool_counts(keys: KeySpace) -> Option<PeerPoolCounts> {
    let _ = keys;
    None
}

/// The sum of `spans`, or `None` when one is `None` or the sum is past the address space.
const fn sum_spans(spans: &[Option<usize>]) -> Option<usize> {
    let mut sum = 0usize;
    let mut rest = spans;
    while let [span, tail @ ..] = rest {
        sum = match span {
            Some(span) => match sum.checked_add(*span) {
                Some(sum) => sum,
                None => return None,
            },
            None => return None,
        };
        rest = tail;
    }
    Some(sum)
}

impl PeerTables<Profile> {
    /// Empty tables, for a peer that has said nothing yet. `const` on the fixed
    /// backing, so a session slot that holds them can be a `static`.
    #[cfg(any(not(feature = "alloc"), feature = "bounded-heapless"))]
    pub const fn new() -> Self {
        Self::new_static()
    }

    /// Empty tables held to no bound until the session opened over them states its own
    /// ([`Self::limit_to`]): [`Self::unstated_static`] on the fixed backing.
    #[cfg(any(not(feature = "alloc"), feature = "bounded-heapless"))]
    pub const fn unstated() -> Self {
        Self::unstated_static()
    }

    /// Empty tables, for a peer that has said nothing yet.
    #[cfg(all(feature = "alloc", not(feature = "bounded-heapless")))]
    pub fn new() -> Self {
        Self::default()
    }

    /// The bytes one session's peer tables take where the table is placed, for
    /// the build's limits: what the deploy file's `limits` keys add up to, read off
    /// the types and not estimated.
    pub const fn bytes() -> usize {
        core::mem::size_of::<Self>()
    }
}

impl<P: Storage> PeerTables<P> {
    /// Hold the tables to the limits `limits` states: what the creator of the session resolved
    /// for it. In place, as a slot's tables are placed before a session is opened in them; what
    /// each table holds is kept, and what it is asked for next is held to the new quota.
    /// [`Self::forget_peer`] keeps the quotas; a session opened in the slot next states its own
    /// here.
    pub fn limit_to(&mut self, limits: &crate::limits::SessionLimits) {
        if let Some(replies) = <P::PeerStages as Presence>::get_mut(&mut self.replies) {
            replies.limit_to(crate::reply_stage::ReplyBounds::of(limits));
        }
        if let Some(finals) = <P::PeerStages as Presence>::get_mut(&mut self.finals) {
            finals.limit_to(limits.max_pending_finals_held());
        }
        self.queries.limit_query_sizes_to(
            limits.query_parameters_max_bytes_held(),
            limits.query_attachment_max_bytes_held(),
        );
        self.subscribers
            .limit_aliases_to(limits.max_peer_keyexpr_aliases_held());
        #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
        self.subscribers
            .limit_interests_to(limits.max_inbound_sub_interests_held());
        #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
        self.subscribers
            .limit_interest_replies_to(limits.max_pending_declares_held());
        let remote_decls = limits.max_remote_decls_held();
        self.remote_subscribers.limit_to(remote_decls);
        self.remote_queryables.limit_to(remote_decls);
        self.tokens.limit_to(remote_decls);
        #[cfg(feature = "liveliness-token")]
        self.token_answers
            .limit_to(limits.max_pending_declares_held());
        let keys = limits.max_keyexpr_bytes_held();
        self.subscribers.limit_keys_to(keys);
        self.remote_subscribers.limit_keys_to(keys);
        self.remote_queryables.limit_keys_to(keys);
        self.tokens.limit_keys_to(keys);
    }

    /// Keep the keys of every row the peer writes from here on in `keys` ([`Storage::Keys`]):
    /// the session's key arena, on the lent policy. Rows lent through the keys held before are
    /// given back through them first, as they lie in the space those keys name and the new keys
    /// may name another. A table of no key arena keeps no key, so what the peer declares is
    /// dropped and counted until it is handed one.
    pub fn keep_keys_in(&mut self, keys: P::Keys) {
        self.release_rows();
        self.keys = keys;
    }

    /// Give every row the tables reach through the set's keys back through them; rows a table
    /// keeps itself are kept.
    fn release_rows(&mut self) {
        self.subscribers.release(&self.keys);
        self.remote_subscribers.release(&self.keys);
        self.remote_queryables.release(&self.keys);
        self.tokens.release(&self.keys);
    }

    /// Forget everything the peer said and everything owed to it, in place: the
    /// session ended, or its slot is being handed to the next one. What the session
    /// itself installed (its own id space and zid) goes too, because the next
    /// session's are its own. The counted refusals are kept by each table: they
    /// say what was asked of the table over its life and are what a report reads.
    ///
    /// In place, because the tables are large and a fresh value built on the stack
    /// to be moved in would cost the stack its whole size.
    pub fn forget_peer(&mut self) {
        self.subscribers.forget_peer(&self.keys);
        #[cfg(feature = "alloc")]
        self.subscribers.clear_own_mapping_space();
        self.subscribers.clear_own_zid();
        self.remote_subscribers.forget(&self.keys);
        self.remote_queryables.forget(&self.keys);
        self.tokens.forget(&self.keys);
        if let Some(replies) = <P::PeerStages as Presence>::get_mut(&mut self.replies) {
            replies.clear();
        }
        if let Some(finals) = <P::PeerStages as Presence>::get_mut(&mut self.finals) {
            finals.clear();
        }
        #[cfg(feature = "liveliness-token")]
        self.token_answers.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caps;

    /// The tables are what the limits say, and they are not zero: a size of zero
    /// would be a table that holds nothing.
    #[test]
    fn the_tables_take_what_the_limits_say() {
        // The keyexpr rows dominate: the aliases and each of the three
        // declaration tables hold `MAX_KEYEXPR_BYTES` of text per row on the fixed
        // backing, and the interest table holds one more.
        let rows = caps::MAX_PEER_KEYEXPR_ALIASES + 3 * caps::MAX_REMOTE_DECLS;
        let floor = rows * caps::MAX_KEYEXPR_BYTES;
        if crate::bounded::ENFORCES_CAPACITY {
            assert!(
                PeerTables::bytes() >= floor,
                "{} bytes cannot hold {rows} rows of {} text bytes",
                PeerTables::bytes(),
                caps::MAX_KEYEXPR_BYTES
            );
        }
        assert!(PeerTables::bytes() > 0);
    }

    /// The pools give a peer's subscriber interests bytes exactly where the build says it keeps
    /// their rows (`KEEPS_INTEREST_ROWS`): an engine that lays its arena out by the constant lays
    /// out the span the pools take, and none where they take none. Turned red by a constant whose
    /// features differ from `PeerPoolRows::interest_bytes`'s.
    #[test]
    fn the_interest_rows_take_bytes_exactly_where_the_build_keeps_them() {
        let rows = PeerPoolRows {
            aliases: 0,
            remote_decls: 0,
            interests: 1,
        };
        assert_eq!(
            rows.interest_bytes().is_some_and(|bytes| bytes > 0),
            KEEPS_INTEREST_ROWS
        );
    }

    /// The tables take the bounds their creator states: held to two, a peer's third alias and
    /// third subscriber are refused and counted, and the quotas outlive a forgotten peer, as the
    /// session's limits outlive one link.
    #[cfg(all(feature = "alloc", feature = "codec-declare"))]
    #[test]
    fn the_tables_take_the_bounds_their_creator_states() {
        use crate::limit_binding::{LimitSpec, Quota};
        use crate::limits::{MaxPeerKeyexprAliases, MaxRemoteDecls, SessionLimits};
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        let mut limits = SessionLimits::defaults();
        let aliases = limits.select_max_peer_keyexpr_aliases(Quota::at_most(2));
        let decls = limits.select_max_remote_decls(Quota::at_most(2));
        if MaxPeerKeyexprAliases::DOMAIN.is_singleton() || MaxRemoteDecls::DOMAIN.is_singleton() {
            assert!(
                aliases.is_err() || decls.is_err(),
                "a build of one value refuses two"
            );
            return;
        }
        aliases.expect("two is inside the domain");
        decls.expect("two is inside the domain");
        let mut tables = PeerTables::new();
        tables.limit_to(&limits);
        let two = Quota::at_most(2);
        assert_eq!(
            (
                tables.subscribers.alias_quota().get(),
                tables.remote_subscribers.quota().get(),
                tables.remote_queryables.quota().get(),
                tables.tokens.quota().get(),
            ),
            (two, two, two, two),
            "every table the peer fills is handed its quota"
        );
        let mut subscribers = crate::declare::subscriber::RemoteSubscriberTable::<
            crate::decl_sink::BoxedDeclSink,
            crate::decl_sink::BoxedUndeclSink,
        >::default();
        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        for round in 0..2 {
            for id in 1..=3u64 {
                let key = std::format!("bound/{id}");
                tables.subscribers.absorb_declare(
                    &tables.keys,
                    &DeclareOwnedVariant::CodecZenohDeclKexpr(fx::decl_kexpr(id, &key)),
                    None::<crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
                );
                subscribers.dispatch_declare(
                    crate::table_view::TableViewMut::new(
                        &mut tables.remote_subscribers,
                        &tables.keys,
                    ),
                    &DeclareOwnedVariant::CodecZenohDeclSubscriber(fx::decl_subscriber(
                        id,
                        0,
                        Some(&key),
                    )),
                    &none,
                );
            }
            assert_eq!(
                (
                    tables.subscribers.alias_count(&tables.keys),
                    tables.subscribers.alias_refusals(&tables.keys),
                    tables.remote_subscribers.declared_count(&tables.keys),
                    tables.remote_subscribers.refusals(&tables.keys),
                ),
                (2, round + 1, 2, round + 1),
                "round {round}: two held and the third refused, the counts kept across a forget"
            );
            tables.forget_peer();
        }
    }

    /// The tables take the key bound their creator states: held to two bytes, a peer's alias
    /// and declared subscriber on a key of three are refused (the subscriber counted, as a row
    /// that cannot hold its key is), what fits is taken, and the bound outlives a forgotten peer.
    #[cfg(all(feature = "alloc", feature = "codec-declare"))]
    #[test]
    fn the_tables_take_the_key_bound_their_creator_states() {
        use crate::limit_binding::{LimitSpec, Quota};
        use crate::limits::{MaxKeyexprBytes, SessionLimits};
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        let mut limits = SessionLimits::defaults();
        let stated = limits.select_max_keyexpr_bytes(Quota::at_most(2));
        if MaxKeyexprBytes::DOMAIN.is_singleton() {
            assert!(stated.is_err(), "a build of one value refuses two");
            return;
        }
        stated.expect("two is inside the domain");
        let mut tables = PeerTables::new();
        tables.limit_to(&limits);
        let two = Quota::at_most(2);
        assert_eq!(
            (
                tables.subscribers.key_quota().get(),
                tables.remote_subscribers.key_quota().get(),
                tables.remote_queryables.key_quota().get(),
                tables.tokens.key_quota().get(),
            ),
            (two, two, two, two),
            "every table the peer fills is handed the key bound"
        );
        let mut subscribers = crate::declare::subscriber::RemoteSubscriberTable::<
            crate::decl_sink::BoxedDeclSink,
            crate::decl_sink::BoxedUndeclSink,
        >::default();
        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        for round in 0..2u32 {
            for (id, key) in [(1u64, "abc"), (2, "ab")] {
                tables.subscribers.absorb_declare(
                    &tables.keys,
                    &DeclareOwnedVariant::CodecZenohDeclKexpr(fx::decl_kexpr(id, key)),
                    None::<crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
                );
                subscribers.dispatch_declare(
                    crate::table_view::TableViewMut::new(
                        &mut tables.remote_subscribers,
                        &tables.keys,
                    ),
                    &DeclareOwnedVariant::CodecZenohDeclSubscriber(fx::decl_subscriber(
                        id,
                        0,
                        Some(key),
                    )),
                    &none,
                );
            }
            assert_eq!(
                (
                    tables.subscribers.alias_count(&tables.keys),
                    tables.remote_subscribers.declared_count(&tables.keys),
                    tables.remote_subscribers.refusals(&tables.keys),
                ),
                (1, 1, round + 1),
                "round {round}: the key of two is held and the key of three refused"
            );
            tables.forget_peer();
        }
    }

    /// A forgotten peer is an empty one, and its counts survive.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_forgotten_peer_holds_nothing_and_keeps_its_counts() {
        let mut tables = PeerTables::new();
        tables.forget_peer();
        assert_eq!(tables.subscribers.alias_count(&tables.keys), 0);
        assert_eq!(tables.remote_subscribers.declared_count(&tables.keys), 0);
        assert_eq!(tables.remote_queryables.declared_count(&tables.keys), 0);
        assert_eq!(tables.tokens.count(&tables.keys), 0);
    }
}

#[cfg(test)]
mod lent_tests {
    //! The tables of a peer lent from a session's arena: the rows lent are what bound them, what
    //! they are lent is what their plan states, and a drain leaves them the rows it found.
    use super::*;
    use crate::bounded::{Region, ARENA_ALIGN};
    use crate::caps;
    use crate::limits::SessionLimits;
    use crate::query_sink::ReplyError;
    use crate::reply_stage::{PartsBody, PartsKind, ReplyParts, ReplyStaging, TimestampParts};
    use crate::sample::QosLevel;
    use core::ptr::NonNull;

    /// One block of an arena's memory, aligned as an arena's spans start.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block([u8; ARENA_ALIGN]);

    /// An arena over `bytes` bytes the test process leaks, so it outlives every table lent from it.
    fn arena(bytes: usize) -> Arena {
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least
        // `bytes` bytes, and is leaked, so nothing else uses it and it outlives every lent table.
        unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) }
    }

    /// `each` rows of every table, and room for `each` replies of 8 bytes on keys of 8.
    pub(super) fn rows(each: usize) -> PeerRows {
        PeerRows {
            pending_declares: each,
            replies: each,
            reply_bytes: ReplyStage::<Lent>::area_bytes(each, 8, 8).expect("a small area"),
            finals: each,
        }
    }

    /// A key arena of `bytes` bytes of blocks, lent from an arena of its own, so the arena the
    /// tables' rows are lent from is laid out by their plan alone.
    fn keys(bytes: usize) -> KeySpace {
        arena(KeySpace::span_bytes(bytes).expect("a small key arena"))
            .lend_keys(bytes, SessionLimits::defaults().max_keyexpr_bytes_held())
            .expect("the arena is the key arena's span")
    }

    /// Pools the faces share of `each` rows of every kind, lent from an arena of their own, so the
    /// arena a peer's tables are lent from is laid out by their plan alone, and named by `keys`,
    /// the key arena the tables that keep rows in them are handed.
    fn pools(each: usize, keys: KeySpace) {
        let rows = PeerPoolRows {
            aliases: each,
            remote_decls: each,
            interests: each,
        };
        lend_peer_pools(
            &mut arena(rows.arena_bytes().expect("small pools")),
            keys,
            rows,
        )
        .expect("the arena is the pools' span");
    }

    fn lent(rows: PeerRows) -> PeerTables<Lent> {
        let keys = keys(1024);
        pools(16, keys);
        PeerTables::<Lent>::lent(&mut arena(1 << 16), keys, rows, &SessionLimits::defaults())
            .expect("the arena has the rows")
    }

    /// A one-byte Put on `"k"` for request `rid`, stamped by `responder` and `timestamp`.
    pub(super) fn reply<'a>(
        rid: crate::wire_id::RequestId,
        responder: Option<(&'a [u8], u32)>,
        timestamp: Option<TimestampParts<'a>>,
    ) -> ReplyParts<'a> {
        ReplyParts {
            rid,
            keyexpr: "k",
            responder,
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            kind: PartsKind::Reply {
                body: PartsBody::Put(b"v"),
                encoding: None,
                timestamp,
                attachment: None,
                source_info: None,
            },
        }
    }

    /// A peer's tables of the region policy, their stagings' rows and their key arena, as a region of
    /// the build's shape lays them out.
    struct OnePeer {
        tables: PeerTables<Region>,
        rows: PeerTableRows,
        keys: crate::key_arena::KeyArena<4096>,
    }

    // SAFETY: every field is `ZeroEmpty`.
    unsafe impl ZeroEmpty for OnePeer {}

    /// A zeroed `OnePeer` whose tables are lent their stagings' rows and the key arena as a
    /// region's set lends them, given back by [`free_one_peer`].
    fn one_peer() -> (*mut OnePeer, std::alloc::Layout) {
        let layout = std::alloc::Layout::new::<OnePeer>();
        // SAFETY: the layout is of a type of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<OnePeer>();
        assert!(!block.is_null(), "the test allocator answers");
        // SAFETY: the zeroed block is a `OnePeer`, every field of which is `ZeroEmpty`; the key
        // arena is projected from the block's pointer, aligned, and stays in the block until the
        // tables are dropped.
        let space = unsafe {
            crate::key_arena::KeyArena::space_at(
                NonNull::new_unchecked(core::ptr::addr_of_mut!((*block).keys)),
                4096,
                SessionLimits::BUILD.max_keyexpr_bytes_held(),
            )
        };
        // SAFETY: the tables field alone, projected from the block; the rows beside them are lent
        // through the block's pointer, made of no reference, apart from the tables and of zero
        // bytes, and stay until the tables are dropped.
        unsafe {
            let tables = &mut *core::ptr::addr_of_mut!((*block).tables);
            tables.lend_rows(NonNull::new_unchecked(core::ptr::addr_of_mut!(
                (*block).rows
            )));
            tables.keep_keys_in(LentKeys::from(space));
        }
        (block, layout)
    }

    /// Drop the tables of a `OnePeer` [`one_peer`] made, in place, while their key arena is still
    /// in the block, and give the block back.
    fn free_one_peer(block: *mut OnePeer, layout: std::alloc::Layout) {
        // SAFETY: the tables are whole and dropped once; the block was given with `layout`.
        unsafe {
            core::ptr::drop_in_place(core::ptr::addr_of_mut!((*block).tables));
            std::alloc::dealloc(block.cast::<u8>(), layout);
        }
    }

    /// A peer's tables of the region policy of all zero bytes, lent their stagings' rows and the
    /// key arena by their set, keep no stage of replies or of Finals, in no byte: the region's
    /// session answers its peer's queries into a stage of its own and owes their Finals in the
    /// queryables' plane. Bound to the build's limits, a staging holds its build's bound of rows,
    /// in the rows beside the tables, and refuses the next. Turned red by a stage that comes back
    /// into the region's tables, by a staging not lent its rows by `PeerTables::lend_rows`, or by
    /// a zero field that is not an empty one.
    #[test]
    fn region_peer_tables_of_zero_bytes_keep_no_stage_and_hold_their_build_bounds() {
        let (peer, layout) = one_peer();
        // SAFETY: the tables field alone, projected from the block.
        let tables = unsafe { &mut *core::ptr::addr_of_mut!((*peer).tables) };
        assert_eq!(
            core::mem::size_of_val(&tables.replies),
            0,
            "no stage of replies"
        );
        assert_eq!(
            core::mem::size_of_val(&tables.finals),
            0,
            "no stage of Finals"
        );
        assert_eq!(tables.queries.requester(), None);
        tables.limit_to(&SessionLimits::BUILD);
        #[cfg(feature = "liveliness-token")]
        {
            // Each chain of an Interest no token matches is its `Final` alone.
            let none = crate::declare::local_token::LocalTokenRegistry::new();
            let mut chains = 0;
            while tables.token_answers.stage(&none, None, chains + 1).is_ok() {
                chains += 1;
            }
            assert_eq!(chains as usize, caps::MAX_PENDING_DECLARES);
            assert_eq!(tables.token_answers.refusals(), 1);
            assert_eq!(
                tables.token_answers.as_ptr() as usize,
                // SAFETY: a field of the block, read as a place only.
                unsafe { core::ptr::addr_of!((*peer).rows.token_answers) } as usize,
                "the staging's rows are the ones beside the tables"
            );
        }
        free_one_peer(peer, layout);
    }

    /// A staged answer of a peer's tables of the region policy, read where it lies through the
    /// block's pointer, still reads the chain staged first after the tables, referenced as
    /// `&mut`, staged the next chain behind it and drained the first: the staging's rows lie apart
    /// from the tables, their set's place reaches them from the block, and a row does not move
    /// while the tables change. Turned red, under Miri, by a staging that reaches its rows through
    /// a reference to itself or to the tables, whose writes end the block's pointer to the row.
    #[cfg(feature = "liveliness-token")]
    #[test]
    fn a_region_peers_staged_answer_read_in_place_stands_while_its_tables_change() {
        use crate::declare::local_token::{DeclResponseItem, LocalTokenRegistry};
        let (peer, layout) = one_peer();
        // SAFETY: the tables field alone, projected from the block.
        let tables = unsafe { &mut *core::ptr::addr_of_mut!((*peer).tables) };
        tables.limit_to(&SessionLimits::BUILD);
        let none = LocalTokenRegistry::new();
        assert!(tables.token_answers.stage(&none, None, 1).is_ok());
        // The first row's place, of the block's provenance: no reference to the tables or to
        // their rows is made of it.
        // SAFETY: a field of the block, read as a place only.
        let row =
            unsafe { core::ptr::addr_of!((*peer).rows.token_answers) }.cast::<DeclResponseItem>();
        if caps::MAX_PENDING_DECLARES > 1 {
            assert!(tables.token_answers.stage(&none, None, 2).is_ok());
        }
        // SAFETY: the row holds the first chain's `Final`, which nothing changes during the read.
        let first = unsafe { matches!(*row, DeclResponseItem::Final { interest_id: 1 }) };
        assert!(first, "the first chain's Final where it was staged");
        assert!(matches!(
            tables.token_answers.next_answer(),
            Some(DeclResponseItem::Final { interest_id: 1 })
        ));
        free_one_peer(peer, layout);
    }

    /// What lending a peer's tables takes from an arena is what their plan states, to the byte.
    #[test]
    fn lent_peer_tables_take_the_bytes_their_plan_states() {
        let rows = rows(2);
        let mut memory = arena(1 << 16);
        let keys = keys(64);
        pools(1, keys);
        let tables = PeerTables::<Lent>::lent(&mut memory, keys, rows, &SessionLimits::defaults())
            .expect("the arena has the rows");
        let planned = PeerTables::<Lent>::arena_bytes(rows).expect("within the address space");
        assert_eq!(memory.high_water(), planned);
        assert!(planned > 0, "a plan of two rows each lends something");
        drop(tables);
    }

    /// A peer's lent tables lie where their description counts them: each staging and stage at
    /// the offset the plan's count of the lines before it says, none meeting, each holding its
    /// count, the reply stage's bytes a line of rows of one byte; the lines summed and the side's
    /// row to compose keys in are what `arena_bytes` counts. Turned red by a line of another count
    /// (the reply bytes lent the replies' rows), or by a stage left out of the description.
    #[test]
    fn lent_peer_tables_lie_where_their_description_counts_them() {
        use crate::bounded::RowCount;
        let rows = rows(2);
        let keys = keys(64);
        let mut memory = arena(1 << 16);
        pools(1, keys);
        let tables = PeerTables::<Lent>::lent(&mut memory, keys, rows, &SessionLimits::defaults())
            .expect("the arena has the rows");
        let lines = PeerTables::<Lent>::LINES;
        assert_eq!(
            lines.seq_lines().len(),
            usize::from(cfg!(all(
                feature = "declare-subscriber",
                feature = "interest-answer"
            ))) + usize::from(cfg!(feature = "liveliness-token"))
                + 3,
            "each staging the build keeps, the reply stage's two columns and the Finals"
        );
        assert!(lines
            .seq_lines()
            .iter()
            .any(|line| line.count == RowCount::ReplyBytes && line.stride == 1));
        // SAFETY: the lines are the lent tables' own description, read and not written.
        let laid = unsafe {
            crate::bounded::assert_lent_as_described(
                NonNull::from(&tables).cast::<u8>(),
                core::mem::size_of::<PeerTables<Lent>>(),
                lines.seq_lines(),
                &rows.counts(),
            )
        };
        let compose = SubscriberPeer::<Lent>::compose_bytes().expect("small");
        assert_eq!(Some(laid + compose), PeerTables::<Lent>::arena_bytes(rows));
        assert_eq!(memory.high_water(), laid + compose);
    }

    /// Tables written where they lie and lent their rows there are the tables `lent` makes by
    /// value: the same bytes of the arena, one row of each table that bounds them, the quotas.
    #[test]
    fn peer_tables_lent_in_place_are_the_tables_lent_by_value() {
        let rows = rows(1);
        let limits = SessionLimits::defaults();
        let mut by_value_memory = arena(1 << 16);
        let by_value_keys = keys(64);
        pools(1, by_value_keys);
        let mut by_value =
            PeerTables::<Lent>::lent(&mut by_value_memory, by_value_keys, rows, &limits)
                .expect("the rows");
        let mut memory = arena(1 << 16);
        let mut place = MaybeUninit::<PeerTables<Lent>>::uninit();
        let in_place = PeerTables::init_in(&mut place);
        assert!(
            !in_place.finals.has_room(),
            "CONTROL: tables of no rows refuse a Final"
        );
        let in_place_keys = keys(64);
        pools(1, in_place_keys);
        in_place
            .lend_rows(&mut memory, in_place_keys, rows, &limits)
            .expect("the arena has the rows");
        assert_eq!(
            memory.high_water(),
            by_value_memory.high_water(),
            "the same tables lent in the same order take the same bytes"
        );
        for tables in [&mut by_value, &mut *in_place] {
            assert_eq!(tables.replies.stage_parts(reply(1, None, None)), Ok(()));
            assert_eq!(
                tables.replies.stage_parts(reply(2, None, None)),
                Err(ReplyError::StagingFull)
            );
            assert!(tables.finals.arrive(PEER_LINK, 1, 0));
            tables.finals.owe(PEER_LINK, 1, QosLevel::DEFAULT);
            assert!(!tables.finals.has_room(), "one row of Finals");
            #[cfg(feature = "liveliness-token")]
            {
                let none = crate::declare::local_token::LocalTokenRegistry::new();
                assert!(tables.token_answers.stage(&none, None, 1).is_ok());
                assert!(tables.token_answers.stage(&none, None, 2).is_err());
            }
        }
        // SAFETY: `init_in` wrote the whole tables into `place`, and they are dropped once.
        unsafe { place.assume_init_drop() };
    }

    /// Tables of the lent policy made by their place written zero, then lent their rows and held
    /// to the session's limits, are the tables `init_in` writes and lends: the same bytes of the
    /// arena, one row of each table that bounds them, and a subscriber the peer declares held in
    /// the session's pools and matched. Turned red by a table of the lent policy whose zero bytes
    /// are not an empty one (a pooled head that takes no row of its pool, a compose row read as
    /// lent), or by a bound the session's limits leave unstated.
    #[test]
    fn lent_peer_tables_of_zero_bytes_are_the_tables_init_in_writes() {
        let rows = rows(1);
        let limits = SessionLimits::defaults();
        let mut written_memory = arena(1 << 16);
        let written_keys = keys(1024);
        pools(4, written_keys);
        let mut written_place = MaybeUninit::<PeerTables<Lent>>::uninit();
        let written = PeerTables::init_in(&mut written_place);
        written
            .lend_rows(&mut written_memory, written_keys, rows, &limits)
            .expect("the arena has the rows");

        let mut memory = arena(1 << 16);
        let zero_keys = keys(1024);
        pools(4, zero_keys);
        let mut place = MaybeUninit::<PeerTables<Lent>>::zeroed();
        // SAFETY: `PeerTables<Lent>` is `ZeroEmpty`: the zeroed place is whole tables of no rows.
        let zeroed = unsafe { place.assume_init_mut() };
        assert!(zeroed.replies.is_empty());
        assert_eq!(zeroed.finals.len(), 0);
        #[cfg(feature = "storage-profile")]
        assert_eq!(zeroed.remote_subscribers.declared_count(&zeroed.keys), 0);
        zeroed
            .lend_rows(&mut memory, zero_keys, rows, &limits)
            .expect("the arena has the rows");
        assert_eq!(
            memory.high_water(),
            written_memory.high_water(),
            "the same tables lent in the same order take the same bytes"
        );
        for tables in [&mut *written, &mut *zeroed] {
            assert_eq!(tables.replies.stage_parts(reply(1, None, None)), Ok(()));
            assert_eq!(
                tables.replies.stage_parts(reply(2, None, None)),
                Err(ReplyError::StagingFull)
            );
            assert!(tables.finals.arrive(PEER_LINK, 1, 0));
            tables.finals.owe(PEER_LINK, 1, QosLevel::DEFAULT);
            assert!(!tables.finals.has_room(), "one row of Finals");
        }
        #[cfg(all(
            feature = "storage-profile",
            feature = "alloc",
            feature = "codec-declare",
            feature = "declare-subscriber"
        ))]
        {
            let mut table = RemoteSubscribers::default();
            for tables in [&mut *written, &mut *zeroed] {
                declare_subscriber(&mut table, tables, 1, "demo/z/1");
                assert!(tables
                    .remote_subscribers
                    .has_matching(&tables.keys, "demo/z/1"));
                assert_eq!(tables.remote_subscribers.declared_count(&tables.keys), 1);
            }
            #[cfg(feature = "peer-row-pools")]
            for keys in [written_keys, zero_keys] {
                assert_eq!(
                    peer_pool_counts(keys)
                        .expect("shared pools")
                        .subscribers
                        .used,
                    1,
                    "the declaration lies in a row of the session's pool"
                );
            }
        }
        // SAFETY: each place holds whole tables, made by `init_in` or by their zero bytes, and
        // each is dropped once.
        unsafe {
            written_place.assume_init_drop();
            place.assume_init_drop();
        }
    }

    /// A refusal of the rows leaves the tables written in place whole: they are dropped as tables,
    /// with what was lent before the refusal.
    #[test]
    fn peer_tables_refused_their_rows_in_place_stay_whole() {
        let rows = rows(1);
        let planned = PeerTables::<Lent>::arena_bytes(rows).expect("within the address space");
        let mut place = MaybeUninit::<PeerTables<Lent>>::uninit();
        let keys = keys(64);
        pools(1, keys);
        let refused = PeerTables::init_in(&mut place).lend_rows(
            &mut arena(planned - 1),
            keys,
            rows,
            &SessionLimits::defaults(),
        );
        assert!(matches!(refused, Err(LendRefused::Exhausted { .. })));
        // SAFETY: `init_in` wrote the whole tables into `place`, a refused lend leaves them whole,
        // and they are dropped once.
        unsafe { place.assume_init_drop() };
    }

    /// An arena one byte short of the plan refuses the tables as exhausted.
    #[test]
    fn lent_peer_tables_the_arena_cannot_hold_are_refused() {
        let rows = rows(1);
        let planned = PeerTables::<Lent>::arena_bytes(rows).expect("within the address space");
        let keys = keys(64);
        pools(1, keys);
        let refused = PeerTables::<Lent>::lent(
            &mut arena(planned - 1),
            keys,
            rows,
            &SessionLimits::defaults(),
        );
        assert!(matches!(refused, Err(LendRefused::Exhausted { .. })));
    }

    /// A table asked for more rows than the build's capacity is refused, not lent its ceiling.
    #[test]
    fn lent_peer_tables_over_the_build_are_refused() {
        let over = PeerRows {
            finals: caps::MAX_PENDING_FINALS + 1,
            ..rows(1)
        };
        let keys = keys(64);
        pools(1, keys);
        let refused =
            PeerTables::<Lent>::lent(&mut arena(1 << 20), keys, over, &SessionLimits::defaults());
        assert!(matches!(
            refused,
            Err(LendRefused::OverCeiling { rows: asked, ceiling })
                if asked == caps::MAX_PENDING_FINALS + 1 && ceiling == caps::MAX_PENDING_FINALS
        ));
    }

    /// One reply and one `Final` lent: the second of each is refused and counted, and a drain
    /// leaves the rows it found, so the next of each is taken.
    #[test]
    fn a_lent_peer_refuses_past_its_rows_and_keeps_them_across_a_drain() {
        let mut tables = lent(rows(1));
        assert_eq!(tables.replies.stage_parts(reply(1, None, None)), Ok(()));
        assert_eq!(
            tables.replies.stage_parts(reply(2, None, None)),
            Err(ReplyError::StagingFull)
        );
        assert_eq!(tables.replies.refusals().staging_full, 1);
        let mut drained = 0;
        tables.replies.drain_parts(|_| drained += 1);
        assert_eq!(drained, 1);
        assert_eq!(
            tables.replies.stage_parts(reply(3, None, None)),
            Ok(()),
            "the drain kept the row the arena lent"
        );

        assert!(tables.finals.has_room());
        assert!(tables.finals.arrive(PEER_LINK, 1, 0));
        tables.finals.owe(PEER_LINK, 1, QosLevel::DEFAULT);
        assert!(!tables.finals.has_room(), "the one row holds a Final");
        let mut owed = 0;
        tables.finals.end_owed(PEER_LINK, |_, _| owed += 1);
        assert_eq!(owed, 1);
        assert!(
            tables.finals.has_room(),
            "letting go of what is owed keeps the row the arena lent"
        );
        assert!(tables.finals.arrive(PEER_LINK, 2, 0));
        tables.finals.owe(PEER_LINK, 2, QosLevel::DEFAULT);
        assert_eq!(tables.finals.len(), 1);
    }

    /// The identities a staged reply carries are inline in its row, not tables of their own: a
    /// lent stage holds the responder's zid and, in a build that keeps a reply's timestamp, the
    /// timestamp's.
    #[test]
    fn a_lent_stage_holds_a_replys_identities() {
        let mut tables = lent(rows(1));
        let stamp = TimestampParts {
            time: 42,
            zid: &[4, 5],
        };
        assert_eq!(
            tables
                .replies
                .stage_parts(reply(1, Some((&[1, 2, 3], 7)), Some(stamp))),
            Ok(())
        );
        let parts = tables.replies.parts(0).expect("one reply staged");
        assert_eq!(parts.responder, Some((&[1u8, 2, 3][..], 7)));
        let PartsKind::Reply {
            body: PartsBody::Put(_),
            timestamp,
            ..
        } = parts.kind
        else {
            panic!("a Put was staged");
        };
        assert_eq!(
            timestamp.map(|ts| (ts.time, ts.zid)),
            cfg!(feature = "pubsub-timestamp").then_some((42, &[4u8, 5][..]))
        );
    }

    /// The answers staged to a peer's interest are taken out for the drain and the staging keeps
    /// its rows: the next interest's answer is staged in them.
    #[cfg(all(
        feature = "alloc",
        feature = "declare-subscriber",
        feature = "interest-answer"
    ))]
    #[test]
    fn a_lent_peer_side_stages_again_after_a_take() {
        use crate::pubsub::{SubInterestReply, SubscriberTable};
        use crate::sink::BoxedSink;

        let mut tables = lent(rows(2));
        let mut table = SubscriberTable::<BoxedSink>::default();
        for interest in [7u64, 8] {
            table.respond_to_subscriber_interest_borrowed(
                crate::table_view::TableViewMut::new(&mut tables.subscribers, &tables.keys),
                interest,
                Some("demo/**"),
                false,
                true,
                false,
            );
            let staged = tables.subscribers.take_staged_sub_interest_replies();
            assert!(
                staged.iter().any(|item| matches!(
                    item,
                    SubInterestReply::Final { interest_id } if *interest_id == interest
                )),
                "interest {interest}: its chain was staged in the side's rows"
            );
        }
    }

    /// The liveliness plane's staging is lent too: an answer is held in its row.
    #[cfg(feature = "liveliness-token")]
    #[test]
    fn a_lent_peer_holds_a_liveliness_answer() {
        let mut tables = lent(rows(1));
        let none = crate::declare::local_token::LocalTokenRegistry::new();
        assert!(tables.token_answers.stage(&none, None, 1).is_ok());
        assert!(tables.token_answers.stage(&none, None, 2).is_err());
        assert_eq!(
            tables.token_answers.refusals(),
            1,
            "the chain the lent row could not take is counted"
        );
    }

    /// An interest the peer asks keeps its key in the key arena the tables were handed, though
    /// the interest side's rows are lent after the arena is handed (`PeerTables::lend_rows`): the
    /// row is held with its key, and the answer is more than a `Final` alone.
    #[cfg(all(
        feature = "alloc",
        feature = "declare-subscriber",
        feature = "interest-future"
    ))]
    #[test]
    fn a_lent_peers_interest_keeps_its_key_in_the_key_arena() {
        use crate::key_arena::block_bytes;
        use crate::pubsub::SubscriberTable;
        use crate::sink::BoxedSink;

        let keys = keys(256);
        pools(4, keys);
        let mut tables = PeerTables::<Lent>::lent(
            &mut arena(1 << 16),
            keys,
            rows(1),
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows");
        let mut table = SubscriberTable::<BoxedSink>::default();
        table.respond_to_subscriber_interest_borrowed(
            crate::table_view::TableViewMut::new(&mut tables.subscribers, &tables.keys),
            7,
            Some("demo/**"),
            false,
            true,
            false,
        );
        assert_eq!(
            keys.counts().used,
            block_bytes("demo/**".len()).expect("a short key"),
            "the interest's row keeps its key in the arena"
        );
    }

    /// The table a peer's subscriber declarations are dispatched through.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    type RemoteSubscribers = crate::declare::subscriber::RemoteSubscriberTable<
        crate::decl_sink::BoxedDeclSink,
        crate::decl_sink::BoxedUndeclSink,
    >;

    /// The peer declares a subscriber `id` on `key` into `tables`.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    fn declare_subscriber(
        table: &mut RemoteSubscribers,
        tables: &mut PeerTables<Lent>,
        id: u64,
        key: &str,
    ) {
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(&mut tables.remote_subscribers, &tables.keys),
            &DeclareOwnedVariant::CodecZenohDeclSubscriber(fx::decl_subscriber(id, 0, Some(key))),
            &none,
        );
    }

    /// The peer aliases `key` under `id` in `tables`.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    fn declare_alias(tables: &mut PeerTables<Lent>, id: u64, key: &str) {
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        tables.subscribers.absorb_declare(
            &tables.keys,
            &DeclareOwnedVariant::CodecZenohDeclKexpr(fx::decl_kexpr(id, key)),
            None::<crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
        );
    }

    /// What a peer declares is kept in the session's key arena, a block of each key's length,
    /// and reads back as it was declared: an alias resolves to its literal and a subscriber
    /// matches its key. Forgetting the peer gives every block back, and the next peer's key of
    /// the same length takes the same bytes, the arena's peak unmoved.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    #[test]
    fn a_lent_peers_keys_lie_in_the_key_arena_and_read_back_as_declared() {
        use crate::key_arena::block_bytes;

        let keys = keys(256);
        pools(4, keys);
        let mut tables = PeerTables::<Lent>::lent(
            &mut arena(1 << 16),
            keys,
            rows(1),
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows");
        let mut table = RemoteSubscribers::default();
        declare_alias(&mut tables, 3, "demo/alias");
        declare_subscriber(&mut table, &mut tables, 1, "demo/sub/x");
        assert_eq!(
            tables
                .subscribers
                .resolve_inbound_mapping(&tables.keys, 3)
                .as_deref(),
            Some("demo/alias")
        );
        assert!(tables
            .remote_subscribers
            .has_matching(&tables.keys, "demo/sub/x"));
        assert!(!tables
            .remote_subscribers
            .has_matching(&tables.keys, "demo/other"));
        let blocks = block_bytes("demo/alias".len()).expect("short")
            + block_bytes("demo/sub/x".len()).expect("short");
        assert_eq!(keys.counts().used, blocks, "a block of each key's length");
        let peak = keys.counts().peak;
        tables.forget_peer();
        assert_eq!(
            keys.counts().used,
            0,
            "a forgotten peer gives every block back"
        );
        declare_alias(&mut tables, 4, "demo/again");
        assert_eq!(
            tables
                .subscribers
                .resolve_inbound_mapping(&tables.keys, 4)
                .as_deref(),
            Some("demo/again")
        );
        assert_eq!(
            keys.counts().peak,
            peak,
            "the blocks given back are taken again"
        );
    }

    /// A peer's declaration whose key finds no room in the session's key arena is dropped and
    /// counted with its table's refusals, as one its table has no room for is, and the arena
    /// counts the key it refused; the room a withdrawal gives back takes the next declaration.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    #[test]
    fn a_peers_declaration_the_key_arena_cannot_hold_is_dropped_and_counted() {
        use crate::key_arena::block_bytes;
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        if caps::MAX_REMOTE_DECLS < 2 {
            // A table of one row refuses the second declaration by itself.
            return;
        }
        let keys = keys(block_bytes("demo/k/1".len()).expect("short"));
        pools(4, keys);
        let mut tables = PeerTables::<Lent>::lent(
            &mut arena(1 << 16),
            keys,
            rows(1),
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows");
        let mut table = RemoteSubscribers::default();
        declare_subscriber(&mut table, &mut tables, 1, "demo/k/1");
        declare_subscriber(&mut table, &mut tables, 2, "demo/k/2");
        assert_eq!(
            (
                tables.remote_subscribers.declared_count(&tables.keys),
                tables.remote_subscribers.refusals(&tables.keys),
                keys.counts().refused,
            ),
            (1, 1, 1),
            "(declarations held, refused by the table, keys the arena refused)"
        );
        assert!(!tables
            .remote_subscribers
            .has_matching(&tables.keys, "demo/k/2"));
        declare_alias(&mut tables, 5, "demo/k/5");
        assert_eq!(
            (
                tables.subscribers.alias_count(&tables.keys),
                tables.subscribers.alias_refusals(&tables.keys)
            ),
            (0, 1),
            "an alias with no room for its key is dropped and counted too"
        );
        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(&mut tables.remote_subscribers, &tables.keys),
            &DeclareOwnedVariant::CodecZenohUndeclSubscriber(fx::undecl_subscriber(1)),
            &none,
        );
        declare_subscriber(&mut table, &mut tables, 2, "demo/k/2");
        assert_eq!(tables.remote_subscribers.declared_count(&tables.keys), 1);
        assert!(
            tables
                .remote_subscribers
                .has_matching(&tables.keys, "demo/k/2"),
            "the block the withdrawal gave back holds the next key"
        );
    }

    /// Faces' tables, each lent its own rows and all keeping what their peers declare in one set of
    /// pools and one key arena.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber",
        feature = "peer-row-pools"
    ))]
    fn faces_sharing(count: usize, keys: KeySpace) -> std::vec::Vec<PeerTables<Lent>> {
        (0..count)
            .map(|_| {
                PeerTables::<Lent>::lent(
                    &mut arena(1 << 16),
                    keys,
                    rows(1),
                    &SessionLimits::defaults(),
                )
                .expect("the arena has the rows")
            })
            .collect()
    }

    /// A session of one face keeps what its peer writes in the session's pools, as a session of
    /// many does: the face's declarations take rows of the pool, counted there, and its table
    /// refuses past its own bound while the pool has rows left. One form of the relation, whatever
    /// the faces. Turned red by a session of one face whose tables keep their rows apart from the
    /// pools (`peer_pool_counts` then reads no row used).
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber",
        feature = "peer-row-pools"
    ))]
    #[test]
    fn one_faces_tables_keep_their_rows_in_the_sessions_pools() {
        let keys =
            keys((caps::MAX_REMOTE_DECLS + 1) * crate::key_arena::block_bytes(16).expect("short"));
        pools(caps::MAX_REMOTE_DECLS + 1, keys);
        let mut faces = faces_sharing(1, keys);
        let mut table = RemoteSubscribers::default();
        for id in 1..=caps::MAX_REMOTE_DECLS as u64 + 1 {
            declare_subscriber(
                &mut table,
                &mut faces[0],
                id,
                &std::format!("demo/one/{id}"),
            );
        }
        let counts = peer_pool_counts(keys).expect("the session lent its pools");
        assert_eq!(
            (counts.subscribers.used, counts.subscribers.refused),
            (caps::MAX_REMOTE_DECLS, 0),
            "the face's rows lie in the pool, the pool refusing none"
        );
        assert_eq!(
            (
                faces[0].remote_subscribers.declared_count(&faces[0].keys),
                faces[0].remote_subscribers.refusals(&faces[0].keys)
            ),
            (caps::MAX_REMOTE_DECLS, 1),
            "the face's own bound refuses the next"
        );
    }

    /// Eight faces whose peers each declare two subscribers fit a pool of sixteen rows, where
    /// their bounds add up to eight times `MAX_REMOTE_DECLS`: every one is held and matched, the
    /// ids of one peer apart from another's. The next declaration, on any face, finds the pool full:
    /// it alone is refused, counted by its face's table and by the pool, and every face keeps what
    /// it held; a row another face's peer withdraws takes it.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber",
        feature = "peer-row-pools"
    ))]
    #[test]
    fn many_faces_declaring_a_few_fit_a_pool_far_smaller_than_their_bounds() {
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        const FACES: usize = 8;
        if caps::MAX_REMOTE_DECLS < 3 {
            // A table of fewer rows refuses the third declaration by itself.
            return;
        }
        let keys = keys(4096);
        pools(FACES * 2, keys);
        let mut faces = faces_sharing(FACES, keys);
        let mut table = RemoteSubscribers::default();
        for (n, tables) in faces.iter_mut().enumerate() {
            for id in 1..=2u64 {
                declare_subscriber(&mut table, tables, id, &std::format!("demo/{n}/{id}"));
            }
        }
        assert_eq!(
            peer_pool_counts(keys)
                .expect("shared pools")
                .subscribers
                .used,
            FACES * 2
        );
        for (n, tables) in faces.iter().enumerate() {
            assert_eq!(
                (
                    tables.remote_subscribers.declared_count(&tables.keys),
                    tables.remote_subscribers.refusals(&tables.keys)
                ),
                (2, 0),
                "face {n} holds both of its peer's subscribers"
            );
            assert!(tables
                .remote_subscribers
                .has_matching(&tables.keys, &std::format!("demo/{n}/2")));
            assert!(!tables
                .remote_subscribers
                .has_matching(&tables.keys, &std::format!("demo/{}/1", n + 1)));
        }
        declare_subscriber(&mut table, &mut faces[3], 3, "demo/3/3");
        assert_eq!(
            (
                faces[3].remote_subscribers.declared_count(&faces[3].keys),
                faces[3].remote_subscribers.refusals(&faces[3].keys),
                peer_pool_counts(keys)
                    .expect("shared pools")
                    .subscribers
                    .refused,
            ),
            (2, 1, 1),
            "(held, refused by the face's table, refused by the pool)"
        );
        assert!(!faces[3]
            .remote_subscribers
            .has_matching(&faces[3].keys, "demo/3/3"));
        for (n, tables) in faces.iter().enumerate() {
            assert_eq!(
                tables.remote_subscribers.declared_count(&tables.keys),
                2,
                "face {n} kept its rows"
            );
        }
        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        let face = &mut faces[6];
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(&mut face.remote_subscribers, &face.keys),
            &DeclareOwnedVariant::CodecZenohUndeclSubscriber(fx::undecl_subscriber(1)),
            &none,
        );
        declare_subscriber(&mut table, &mut faces[3], 3, "demo/3/3");
        assert!(
            faces[3]
                .remote_subscribers
                .has_matching(&faces[3].keys, "demo/3/3"),
            "the row face 6's peer withdrew holds face 3's next subscriber"
        );
        assert_eq!(
            peer_pool_counts(keys)
                .expect("shared pools")
                .subscribers
                .used,
            FACES * 2
        );
    }

    /// A peer forgotten gives back exactly the rows it held in the session's pools, its aliases',
    /// subscribers' and interests', and the other face's peer keeps every row it held; the rows
    /// given back take the next peer's declarations.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber",
        feature = "interest-future",
        feature = "peer-row-pools"
    ))]
    #[test]
    fn a_forgotten_peer_gives_back_exactly_its_rows() {
        use crate::pubsub::SubscriberTable;
        use crate::sink::BoxedSink;

        if caps::MAX_REMOTE_DECLS < 3 {
            // A table of fewer rows refuses the third declaration by itself.
            return;
        }
        let keys = keys(4096);
        pools(4, keys);
        let mut faces = faces_sharing(2, keys);
        let mut table = RemoteSubscribers::default();
        let mut interests = SubscriberTable::<BoxedSink>::default();
        declare_alias(&mut faces[0], 1, "demo/a/alias");
        declare_subscriber(&mut table, &mut faces[0], 1, "demo/a/1");
        declare_subscriber(&mut table, &mut faces[0], 2, "demo/a/2");
        let face = &mut faces[0];
        interests.respond_to_subscriber_interest_borrowed(
            crate::table_view::TableViewMut::new(&mut face.subscribers, &face.keys),
            7,
            Some("demo/a/**"),
            false,
            true,
            true,
        );
        declare_alias(&mut faces[1], 1, "demo/b/alias");
        declare_subscriber(&mut table, &mut faces[1], 1, "demo/b/1");
        let held = peer_pool_counts(keys).expect("shared pools");
        assert_eq!(
            (
                held.aliases.used,
                held.subscribers.used,
                held.interests.used
            ),
            (2, 3, 1),
            "CONTROL: (aliases, subscribers, interests) both peers hold"
        );
        faces[0].forget_peer();
        let left = peer_pool_counts(keys).expect("shared pools");
        assert_eq!(
            (
                left.aliases.used,
                left.subscribers.used,
                left.interests.used
            ),
            (1, 1, 0),
            "the forgotten peer's rows went back, and only those"
        );
        assert!(faces[1]
            .remote_subscribers
            .has_matching(&faces[1].keys, "demo/b/1"));
        assert_eq!(
            faces[1]
                .subscribers
                .resolve_inbound_mapping(&faces[1].keys, 1)
                .as_deref(),
            Some("demo/b/alias")
        );
        for id in 1..=3u64 {
            declare_subscriber(&mut table, &mut faces[0], id, &std::format!("demo/c/{id}"));
        }
        assert_eq!(
            faces[0].remote_subscribers.declared_count(&faces[0].keys),
            3
        );
        assert_eq!(
            peer_pool_counts(keys)
                .expect("shared pools")
                .subscribers
                .refused,
            0,
            "the rows given back took them"
        );
    }

    /// Tables of the lent policy that were handed no key arena keep no key: what the peer
    /// declares is dropped and counted, never held under a key of nowhere.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    #[test]
    fn lent_tables_handed_no_key_arena_drop_and_count_what_the_peer_declares() {
        let mut tables = PeerTables::<Lent>::default();
        let mut table = RemoteSubscribers::default();
        declare_subscriber(&mut table, &mut tables, 1, "demo/k/1");
        assert_eq!(
            (
                tables.remote_subscribers.declared_count(&tables.keys),
                tables.remote_subscribers.refusals(&tables.keys)
            ),
            (0, 1)
        );
    }

    /// A set's tables keep their keys through the set's one handle: the description names one
    /// place a plan lends the key arena to, the set's own, and no table of the set another.
    /// Turned red by a table that keeps a handle of its own (a second key line).
    #[test]
    fn a_set_names_one_key_handle_its_tables_share() {
        let lines = PeerTables::<Lent>::places(0, 0);
        assert_eq!(
            lines.key_lines(),
            &[core::mem::offset_of!(PeerTables<Lent>, keys)][..],
            "one key line, at the set's own handle"
        );
    }

    /// Every view the set lends pairs its table with the set's own handle, none with another: the
    /// handle each lends is the set's field itself. Turned red by a view lent a handle of its own
    /// (a default one, another set's).
    #[test]
    fn every_view_a_set_lends_is_lent_the_sets_own_handle() {
        let mut peers = PeerTables::<Lent>::default();
        let own: *const LentKeys = &peers.keys;
        let lent: [*const LentKeys; 8] = [
            peers.subscribers().parts().1,
            peers.remote_subscribers().parts().1,
            peers.remote_queryables().parts().1,
            peers.tokens().parts().1,
            peers.subscribers_mut().parts().1,
            peers.remote_subscribers_mut().parts().1,
            peers.remote_queryables_mut().parts().1,
            peers.tokens_mut().parts().1,
        ];
        let mut views = peers.views_mut();
        let together: [*const LentKeys; 4] = [
            views.subscribers.parts().1,
            views.remote_subscribers.parts().1,
            views.remote_queryables.parts().1,
            views.tokens.parts().1,
        ];
        for (at, keys) in lent.iter().chain(&together).enumerate() {
            assert!(
                core::ptr::eq(*keys, own),
                "view {at} is lent the set's handle"
            );
        }
    }

    /// Tables let go of give every key they keep back through the set's one handle: what the peer
    /// aliased and declared leaves the key arena with the tables. Turned red by a table that keeps
    /// a key past its set (a block stays used).
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    #[test]
    fn tables_let_go_give_their_keys_back_through_the_sets_handle() {
        let keys = keys(256);
        pools(4, keys);
        let mut tables = PeerTables::<Lent>::lent(
            &mut arena(1 << 16),
            keys,
            rows(1),
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows");
        let mut table = RemoteSubscribers::default();
        declare_alias(&mut tables, 3, "demo/alias");
        declare_subscriber(&mut table, &mut tables, 1, "demo/sub/x");
        assert!(
            keys.counts().used > 0,
            "CONTROL: the tables keep their keys"
        );
        drop(tables);
        assert_eq!(
            keys.counts().used,
            0,
            "tables dropped give every block back"
        );
    }
}

#[cfg(all(test, feature = "alloc"))]
mod on_use_tests {
    //! The tables of a peer of the on-use policy: made with their counts and no memory, each takes
    //! its rows at its first value and refuses past its count, and the keys of what the peer
    //! declares are counted against the session's key budget.
    use super::lent_tests::{reply, rows};
    use super::*;
    use crate::bounded::OnUse;
    use crate::limits::SessionLimits;
    use crate::on_use::KeyBudget;
    use crate::query_sink::ReplyError;
    use crate::reply_stage::ReplyStaging;
    use crate::sample::QosLevel;

    /// A key budget of `bytes` the test leaks, so it outlives every table and key counted against
    /// it.
    fn budget(bytes: usize) -> &'static KeyBudget {
        std::boxed::Box::leak(std::boxed::Box::new(KeyBudget::new(
            bytes,
            SessionLimits::defaults().max_keyexpr_bytes_held(),
        )))
    }

    /// A peer's tables of `rows`, their keys counted against `budget`.
    fn counted(rows: PeerRows, budget: &'static KeyBudget) -> PeerTables<OnUse> {
        // SAFETY: the budget is leaked, so it neither moves nor goes while the tables and their keys
        // live.
        let keys = unsafe { budget.keys() };
        PeerTables::<OnUse>::counted(keys, rows, &SessionLimits::defaults())
    }

    /// One reply and one `Final` counted: the second of each is refused, a drain keeps the rows the
    /// first took, and the liveliness staging takes nothing before its first answer and refuses
    /// past its count. Turned red by tables made with the build's bounds rather than the counts
    /// `PeerTables::counted` is handed.
    #[test]
    fn on_use_peer_tables_refuse_past_their_counts_and_keep_their_rows_across_a_drain() {
        let mut tables = counted(rows(1), budget(256));
        assert_eq!(tables.replies.stage_parts(reply(1, None, None)), Ok(()));
        assert_eq!(
            tables.replies.stage_parts(reply(2, None, None)),
            Err(ReplyError::StagingFull)
        );
        let mut drained = 0;
        tables.replies.drain_parts(|_| drained += 1);
        assert_eq!(drained, 1);
        assert_eq!(
            tables.replies.stage_parts(reply(3, None, None)),
            Ok(()),
            "the drain kept the row the first reply took"
        );

        assert!(tables.finals.has_room());
        assert!(tables.finals.arrive(PEER_LINK, 1, 0));
        tables.finals.owe(PEER_LINK, 1, QosLevel::DEFAULT);
        assert!(!tables.finals.has_room(), "one row of Finals");
        let mut owed = 0;
        tables.finals.end_owed(PEER_LINK, |_, _| owed += 1);
        assert_eq!(owed, 1);
        assert!(tables.finals.has_room());

        #[cfg(feature = "liveliness-token")]
        {
            let none = crate::declare::local_token::LocalTokenRegistry::new();
            assert!(
                !tables.token_answers.holds_rows(),
                "nothing is taken before the first answer"
            );
            assert!(tables.token_answers.stage(&none, None, 1).is_ok());
            assert!(tables.token_answers.holds_rows());
            assert!(tables.token_answers.stage(&none, None, 2).is_err());
        }
    }

    /// What a peer declares keeps its key counted against the session's budget, as the key arena
    /// would count its block, and reads back as it was declared; forgetting the peer gives every
    /// key's bytes back. Turned red by tables that are not handed the budget (a peer's key is then
    /// refused), or by a key whose bytes the budget does not get back.
    #[cfg(all(feature = "codec-declare", feature = "declare-subscriber"))]
    #[test]
    fn an_on_use_peers_keys_are_counted_against_the_budget_and_given_back() {
        use crate::key_arena::block_bytes;
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        let budget = budget(256);
        let mut tables = counted(rows(1), budget);
        tables.subscribers.absorb_declare(
            &tables.keys,
            &DeclareOwnedVariant::CodecZenohDeclKexpr(fx::decl_kexpr(3, "demo/alias")),
            None::<crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
        );
        let mut table = crate::declare::subscriber::RemoteSubscriberTable::<
            crate::decl_sink::BoxedDeclSink,
            crate::decl_sink::BoxedUndeclSink,
        >::default();
        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(&mut tables.remote_subscribers, &tables.keys),
            &DeclareOwnedVariant::CodecZenohDeclSubscriber(fx::decl_subscriber(
                1,
                0,
                Some("demo/sub/x"),
            )),
            &none,
        );
        assert_eq!(
            tables
                .subscribers
                .resolve_inbound_mapping(&tables.keys, 3)
                .as_deref(),
            Some("demo/alias")
        );
        assert!(tables
            .remote_subscribers
            .has_matching(&tables.keys, "demo/sub/x"));
        let blocks = block_bytes("demo/alias".len()).expect("short")
            + block_bytes("demo/sub/x".len()).expect("short");
        assert_eq!(
            budget.counts().used,
            blocks,
            "each key counted as its block"
        );
        tables.forget_peer();
        assert_eq!(
            budget.counts().used,
            0,
            "a forgotten peer gives every key's bytes back"
        );
    }

    /// A peer's repeat of a subscriber keyexpr it declared is kept as an alias, whose rows are
    /// taken at the first alias: where the allocator has none, the repeat is refused whole and
    /// counted before its key is made, so no id stands that the application was not told of.
    /// Turned red by a repeat bound before its alias's rows are taken (it would stand, its alias
    /// lost), or by one whose key is made first (the budget would count a refused key).
    #[cfg(all(feature = "codec-declare", feature = "declare-subscriber"))]
    #[test]
    fn an_on_use_subscriber_repeat_with_no_alias_row_is_refused_whole() {
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        let budget = budget(256);
        let mut tables = counted(rows(1), budget);
        let mut table = crate::declare::subscriber::RemoteSubscriberTable::<
            crate::decl_sink::BoxedDeclSink,
            crate::decl_sink::BoxedUndeclSink,
        >::default();
        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        let declare = |id| {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(fx::decl_subscriber(
                id,
                0,
                Some("demo/sub/x"),
            ))
        };
        let (first, repeat) = (declare(1), declare(2));
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(&mut tables.remote_subscribers, &tables.keys),
            &first,
            &none,
        );
        assert_eq!(tables.remote_subscribers.declared_count(&tables.keys), 1);
        crate::test_heap::refused(|| {
            table.dispatch_declare(
                crate::table_view::TableViewMut::new(&mut tables.remote_subscribers, &tables.keys),
                &repeat,
                &none,
            );
        });
        assert_eq!(
            tables.remote_subscribers.declared_count(&tables.keys),
            1,
            "the repeat is not bound"
        );
        assert_eq!(
            tables.remote_subscribers.refusals(&tables.keys),
            1,
            "it is counted as refused"
        );
        assert_eq!(budget.counts().refused, 0, "its key was never made");
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(&mut tables.remote_subscribers, &tables.keys),
            &repeat,
            &none,
        );
        assert_eq!(
            tables.remote_subscribers.declared_count(&tables.keys),
            2,
            "CONTROL: with the allocator's rows the repeat is bound"
        );
    }

    /// The queryable side of the repeat above: a repeat whose alias finds no row is refused whole
    /// and counted before its key is made. Turned red as that test is.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn an_on_use_queryable_repeat_with_no_alias_row_is_refused_whole() {
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        let budget = budget(256);
        let mut tables = counted(rows(1), budget);
        let mut table = crate::declare::queryable::RemoteQueryableTable::<
            crate::decl_sink::BoxedDeclSink,
            crate::decl_sink::BoxedUndeclSink,
        >::default();
        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        let declare = |id| {
            DeclareOwnedVariant::CodecZenohDeclQueryable(fx::decl_queryable(
                id,
                0,
                Some("demo/q/x"),
            ))
        };
        let (first, repeat) = (declare(1), declare(2));
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(&mut tables.remote_queryables, &tables.keys),
            &first,
            &none,
        );
        assert_eq!(tables.remote_queryables.declared_count(&tables.keys), 1);
        crate::test_heap::refused(|| {
            table.dispatch_declare(
                crate::table_view::TableViewMut::new(&mut tables.remote_queryables, &tables.keys),
                &repeat,
                &none,
            );
        });
        assert_eq!(
            tables.remote_queryables.declared_count(&tables.keys),
            1,
            "the repeat is not bound"
        );
        assert_eq!(
            tables.remote_queryables.refusals(&tables.keys),
            1,
            "it is counted as refused"
        );
        assert_eq!(budget.counts().refused, 0, "its key was never made");
        table.dispatch_declare(
            crate::table_view::TableViewMut::new(&mut tables.remote_queryables, &tables.keys),
            &repeat,
            &none,
        );
        assert_eq!(
            tables.remote_queryables.declared_count(&tables.keys),
            2,
            "CONTROL: with the allocator's rows the repeat is bound"
        );
    }
}
