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
//!   the subscribers, queryables and tokens it declared to us, one record of every kind
//!   ([`crate::declare::remote::RemoteDeclPeer`], each kind bound by its own
//!   `MAX_REMOTE_DECLS`), each held to the value the creator of the
//!   session states ([`crate::peer_tables::PeerTables::limit_to`]);
//! - what it ASKED to be told: its subscriber interests
//!   ([`crate::caps::MAX_INBOUND_SUB_INTERESTS`]), whose answers, and those of
//!   the liveliness plane (`declare::local_token::answer_record`), are written where they are
//!   made, for the face's link;
//! - what its queries make us OWE it: the rows of the queries answered, each
//!   held until its `Final` leaves ([`crate::query_rows::FinalHolds`],
//!   [`crate::caps::MAX_PENDING_FINALS`]). A reply is written where its
//!   queryable makes it ([`crate::reply_pass::ReplyPass`]), held to the payload
//!   bound kept here, so no table keeps one.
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
    Arena, At, KeyMaker, Laid, LendRefused, Lent, Profile, Region, RegionLines, Static, Storage,
    ZeroEmpty,
};
use crate::declare::remote::{
    kinds, DeclKind, RemoteDeclPeer, RemoteQueryables, RemoteSubscribers, RemoteTokens,
};
use crate::key_arena::{KeySpace, LentKeys};
use crate::limit_binding::{LimitSpec, Limited, Quota};
use crate::pubsub::SubscriberPeer;
use crate::query::QueryPeer;
use crate::query_rows::FinalHolds;
use crate::reply_stage::{ReplyBounds, ReplyRefusals};
#[cfg(feature = "peer-row-pools")]
use crate::row_pool::{Keyed, RowSpace, SlotSpace};
use crate::session_tables::Presence;
use crate::table_view::{SetLent, TableView, TableViewMut};
use core::mem::MaybeUninit;
use core::ptr::{self, addr_of_mut};

/// The tables of one session's peer. See the module documentation.
///
/// The storage policy `P` is one choice for every table of the peer: the build's
/// [`Profile`] unless a caller names another, so `PeerTables` alone is the build's
/// tables and `PeerTables<Static>` / `PeerTables<Heap>` are the two policies side by
/// side in one build.
pub struct PeerTables<P: Storage = Profile> {
    /// The peer's keyexpr aliases and its subscriber interests ([`Self::subscribers()`]).
    pub(crate) subscribers: SubscriberPeer<P>,
    /// Everything the peer declared to us, of every kind: its subscribers
    /// ([`Self::remote_subscribers()`]), queryables ([`Self::remote_queryables()`]) and liveliness
    /// tokens ([`Self::tokens()`]).
    pub(crate) remote: RemoteDeclPeer<P>,
    /// The rows of the peer's queries, each held from its Request's arrival until the Final it
    /// owes leaves: the session's one table of the queries it answers, as the slot is the
    /// session's; where the policy keeps a stage of them ([`Storage::PeerStages`]).
    pub finals: PeerFinals<P>,
    /// What the peer's queries are judged by: who its link proved it to be, the session's answer
    /// to a key it cannot resolve, the bounds of its queries and the shared memory of their values.
    pub queries: QueryPeer,
    /// The bound a reply to the peer's queries is held to as its queryable makes it
    /// (`MAX_REPLY_PAYLOAD_BYTES`), as the creator of the session stated it ([`Self::limit_to`]).
    reply_bounds: ReplyBounds,
    /// What the replies to the peer's queries were refused since the tables were made, by why.
    reply_refusals: ReplyRefusals,
    /// Where every table of the peer keeps its keys and the rows the peer writes by its own choice
    /// ([`Storage::Keys`]): the session's key arena on the lent and region policies. The set's one
    /// handle, lent to each table on every call that reaches its rows; it is changed only through
    /// [`Self::keep_keys_in`], which gives the rows lent through it back first.
    pub(crate) keys: P::Keys,
}

/// The stage of a peer's tables of the Finals its queries owe: a [`FinalHolds`] where the policy
/// keeps one ([`Storage::PeerStages`]), and no byte on the region policy.
pub type PeerFinals<P> = <<P as Storage>::PeerStages as Presence>::Table<FinalHolds<P>>;

// The region's face keeps no stage of the Finals, in no byte.
const _: () = assert!(core::mem::size_of::<PeerFinals<Region>>() == 0);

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
    /// The least id of `ids` a declaration of `kind` the tables hold is held under.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn least_declared(
        &self,
        kind: crate::declare::remote::DeclKind,
        ids: core::ops::RangeInclusive<u64>,
    ) -> Option<u64> {
        self.remote.least_declared(&self.keys, kind, ids)
    }

    /// The least of `ids` a declaration of `kind` marked unheard still is held under, a token no ask was
    /// for left out where not `apart` ([`crate::declare::remote::RowSaid::apart`]).
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn least_unheard(
        &self,
        kind: crate::declare::remote::DeclKind,
        ids: core::ops::RangeInclusive<u64>,
        apart: bool,
    ) -> Option<u64> {
        self.remote.least_unheard(&self.keys, kind, ids, apart)
    }

    /// The least of `ids` a token its node took back by a word that may be late is held under
    /// ([`crate::declare::remote::RowSaid::in_doubt`]).
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn least_in_doubt(&self, ids: core::ops::RangeInclusive<u64>) -> Option<u64> {
        self.remote.least_in_doubt(&self.keys, ids)
    }

    /// The least of `ids` that is the key of a keyexpr the tables hold.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub(crate) fn least_alias(&self, ids: core::ops::RangeInclusive<u64>) -> Option<u64> {
        self.subscribers.least_alias(&self.keys, ids)
    }

    /// Name by the ids of the member tagged `to` the keys the one tagged `from` declared: a node
    /// met at another address of its group says its keys there again only where it numbers them
    /// for each address, and then each id it declares there names the key it says.
    #[cfg(all(
        feature = "session-multicast",
        feature = "alloc",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile"
    ))]
    pub fn share_aliases(&mut self, from: u64, to: u64) {
        self.subscribers.share_aliases(&self.keys, from, to);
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
                remote: _,
                finals: _,
                queries: _,
                reply_bounds: _,
                reply_refusals: _,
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
            ptr::write(addr_of_mut!((*at).remote), RemoteDeclPeer::default());
            ptr::write(
                addr_of_mut!((*at).finals),
                <P::PeerStages as Presence>::empty::<FinalHolds<P>>(),
            );
            ptr::write(addr_of_mut!((*at).queries), QueryPeer::new());
            ptr::write(addr_of_mut!((*at).reply_bounds), ReplyBounds::BUILD);
            ptr::write(addr_of_mut!((*at).reply_refusals), ReplyRefusals::default());
            ptr::write(addr_of_mut!((*at).keys), P::Keys::default());
            &mut *at
        }
    }
}

/// The set's tables lent at once, each that keeps rows with what the set lends ([`SetLent`]):
/// what a caller that writes one table while it reads another is lent
/// ([`PeerTables::views_mut`]). The peer's declarations are one table, which lends one kind's
/// view at a time.
pub struct PeerTablesMut<'a, P: Storage = Profile> {
    /// The peer's keyexpr aliases and its subscriber interests.
    pub subscribers: TableViewMut<'a, SubscriberPeer<P>>,
    /// Everything the peer declared to us, of every kind.
    pub remote: TableViewMut<'a, RemoteDeclPeer<P>>,
    /// The rows of the peer's queries ([`PeerTables::finals`]).
    pub finals: &'a mut PeerFinals<P>,
    /// What the peer's queries are judged by ([`PeerTables::queries`]).
    pub queries: &'a mut QueryPeer,
}

/// A table that keeps rows is reached only through the set, paired with the set's one key handle:
/// no caller lends it another set's handle, nor moves it out from under its own.
impl<P: Storage> PeerTables<P> {
    /// The peer's keyexpr aliases and its subscriber interests, lent the set's key handle.
    ///
    /// ```
    /// use wz_session_core::peer_tables::PeerTables;
    ///
    /// let mut peers: PeerTables = PeerTables::default();
    /// assert_eq!(peers.subscribers().alias_count(), 0);
    /// peers.subscribers_mut().forget_peer();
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
        TableView::from_set(&self.subscribers, self.set_lent())
    }

    /// [`Self::subscribers()`], to write.
    pub fn subscribers_mut(&mut self) -> TableViewMut<'_, SubscriberPeer<P>> {
        let face = self.face_link();
        TableViewMut::from_set(&mut self.subscribers, SetLent::new(&self.keys, face))
    }

    /// Read the ids the peer declared no key by as `event` tells, where it is the receive's
    /// report of the link these tables read (`IterationEvent::KeyTable`); any other event leaves
    /// them. The one way the tables learn it: every fan of a link's events into them takes each
    /// event here first (`SlotObserverOf::dispatch_event_among`), and an engine that hands a
    /// face's events apart hands them here (`FaceRow::follow_link`).
    #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
    pub fn follow_link(&mut self, event: crate::driver_loop::IterationEvent<'_, '_>) {
        self.subscribers.follow_link(event);
    }

    /// Whether a number the peer declared no key by is yet to show whether the peer holds the session's
    /// dictionary (`crate::driver_loop::DictionaryRead::Said`).
    #[cfg(feature = "shared-key-ids")]
    pub fn awaits_number(&self) -> bool {
        self.subscribers.awaits_number()
    }

    /// `read` of the id and the key `declare`, a key's Declare the tables took, declared: the key it
    /// spells out whole, kept by the tables or not, or the one they hold under the id where it names
    /// it by another. `None`, `read` not called, for a retraction, and for a key named by an id
    /// that names none.
    #[cfg(all(feature = "shared-key-ids", feature = "codec-declare", wz_lent_records))]
    pub fn key_declared<U>(
        &self,
        declare: crate::driver_loop::LentDeclare<'_, '_, '_>,
        read: impl FnOnce(crate::wire_id::ExprId, &str) -> U,
    ) -> Option<U> {
        self.subscribers.key_declared(&self.keys, declare, read)
    }

    /// Everything the peer declared to us, lent what the set lends: each kind's view.
    pub fn remote(&self) -> TableView<'_, RemoteDeclPeer<P>> {
        TableView::from_set(&self.remote, self.set_lent())
    }

    /// [`Self::remote()`], to write.
    pub fn remote_mut(&mut self) -> TableViewMut<'_, RemoteDeclPeer<P>> {
        let face = self.face_link();
        TableViewMut::from_set(&mut self.remote, SetLent::new(&self.keys, face))
    }

    /// The subscribers the peer declared to us, lent what the set lends.
    pub fn remote_subscribers(&self) -> TableView<'_, RemoteSubscribers<P>> {
        self.remote().subscribers()
    }

    /// [`Self::remote_subscribers()`], to write.
    pub fn remote_subscribers_mut(&mut self) -> TableViewMut<'_, RemoteSubscribers<P>> {
        self.remote_mut().into_subscribers()
    }

    /// The queryables the peer declared to us, lent what the set lends.
    pub fn remote_queryables(&self) -> TableView<'_, RemoteQueryables<P>> {
        self.remote().queryables()
    }

    /// [`Self::remote_queryables()`], to write.
    pub fn remote_queryables_mut(&mut self) -> TableViewMut<'_, RemoteQueryables<P>> {
        self.remote_mut().into_queryables()
    }

    /// The liveliness tokens the peer declared to us, lent what the set lends.
    pub fn tokens(&self) -> TableView<'_, RemoteTokens<P>> {
        self.remote().tokens()
    }

    /// [`Self::tokens()`], to write.
    pub fn tokens_mut(&mut self) -> TableViewMut<'_, RemoteTokens<P>> {
        self.remote_mut().into_tokens()
    }

    /// What the set lends each of its tables: its one key handle and the link of its face.
    fn set_lent(&self) -> SetLent<'_, P::Keys> {
        SetLent::new(&self.keys, self.face_link())
    }

    /// The bound a reply to the peer's queries is held to as its queryable makes it, as the
    /// creator of the session stated it ([`Self::limit_to`]); the build's until then.
    pub fn reply_bounds(&self) -> ReplyBounds {
        self.reply_bounds
    }

    /// What the replies to the peer's queries were refused since the tables were made: a reply
    /// past the payload bound ([`Self::reply_bounds`]), refused to the queryable that made it.
    pub fn reply_refusals(&self) -> ReplyRefusals {
        self.reply_refusals
    }

    /// Count what a writer of the replies to the peer's queries refused.
    #[cfg(all(wz_lent_records, feature = "query-queryable"))]
    pub(crate) fn count_reply_refusals(&mut self, refused: ReplyRefusals) {
        let counted = &mut self.reply_refusals;
        counted.payload_too_large = counted
            .payload_too_large
            .saturating_add(refused.payload_too_large);
    }

    /// The set's one key handle, to read what it holds: no table is lent it from here.
    pub fn keys(&self) -> &P::Keys {
        &self.keys
    }

    /// Every table of the set at once, each that keeps rows lent the set's key handle.
    pub fn views_mut(&mut self) -> PeerTablesMut<'_, P> {
        let lent = SetLent::new(&self.keys, self.face_link());
        PeerTablesMut {
            subscribers: TableViewMut::from_set(&mut self.subscribers, lent),
            remote: TableViewMut::from_set(&mut self.remote, lent),
            finals: &mut self.finals,
            queries: &mut self.queries,
        }
    }

    /// Say at which place of its session's table of faces this face lies, before its peer declares
    /// anything: what a row on a key's list names the face by (`tokens_on`). Nothing in a build whose
    /// keys keep no list.
    pub fn set_place(&mut self, at: usize) {
        #[cfg(wz_token_lists)]
        self.remote.set_place(at);
        #[cfg(not(wz_token_lists))]
        let _ = at;
    }
}

#[cfg(feature = "link-sets")]
impl<P: Storage> PeerTables<P> {
    /// Say which link this face came in on: the rows of a table several faces share are
    /// reached through it, and told to it, by their links
    /// ([`crate::link_restriction::RowLinks::admits`]).
    pub fn set_face_link(&mut self, face: crate::link_restriction::FaceLink) {
        self.subscribers.set_face_link(face);
        self.queries.set_face_link(face);
    }
}

#[cfg(feature = "storage-profile")]
impl<P: Storage> PeerTables<P> {
    /// Forget the delivery plan of every key this face's peer declared, each compiled again at its
    /// next read: what the holder of the faces does for each face as the session's tables count
    /// their moves from the start again
    /// ([`crate::session_tables::SessionTables::turn_plans`]).
    // Out of line: the holder's walk of its faces hands each face to a closure, which would
    // otherwise carry this walk twice, in its body and in the shim that calls it.
    #[inline(never)]
    pub fn forget_plans(&self) {
        self.subscribers.forget_plans(&self.keys);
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

impl PeerTables<Static> {
    /// Empty tables of the static policy, for a peer that has said nothing yet.
    /// `const`, so a session slot that holds them can be a `static`.
    pub const fn new_static() -> Self {
        Self::static_with(
            FinalHolds::new_static(),
            QueryPeer::new(),
            ReplyBounds::BUILD,
        )
    }

    /// [`Self::new_static`] held to no bound until the session opened over them states its own
    /// ([`Self::limit_to`]): all zero bytes, so a session slot in a `static` that holds them is
    /// `.bss` and not `.data`, and is the value a slot table taken zeroed from a heap holds.
    pub const fn unstated_static() -> Self {
        Self::static_with(
            FinalHolds::unstated_static(),
            QueryPeer::unstated(),
            ReplyBounds::UNSTATED,
        )
    }

    /// [`Self::new_static`] on the heap, made where they lie: their rows are inline at the build's
    /// capacity, which a test of two peers has no stack for.
    #[cfg(all(test, feature = "alloc"))]
    pub(crate) fn boxed_static() -> alloc::boxed::Box<Self> {
        let layout = core::alloc::Layout::new::<Self>();
        // SAFETY: the tables are a type of some bytes.
        let at = unsafe { alloc::alloc::alloc_zeroed(layout) }.cast::<Self>();
        assert!(!at.is_null(), "the test allocator answers");
        // SAFETY: the block is this call's alone, of the layout a box of the tables is given back
        // with, and at its zero bytes every table is empty (`ZeroEmpty`), of the bounds stated next.
        let mut tables = unsafe { alloc::boxed::Box::from_raw(at) };
        tables.limit_to(&crate::limits::SessionLimits::BUILD);
        tables
    }

    /// Empty tables of the static policy, whose rows of the queries answered and query side are
    /// `finals` and `queries`, a reply to the peer's queries held to `reply_bounds`.
    const fn static_with(
        finals: FinalHolds<Static>,
        queries: QueryPeer,
        reply_bounds: ReplyBounds,
    ) -> Self {
        Self {
            subscribers: SubscriberPeer::new_static(),
            remote: RemoteDeclPeer::new_static(),
            finals,
            queries,
            reply_bounds,
            reply_refusals: ReplyRefusals {
                payload_too_large: 0,
            },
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
    /// The `Final`s owed to the peer's queries (`MAX_PENDING_FINALS`).
    pub finals: usize,
}

// SAFETY: every table of a policy whose peer's tables are empty at zero bytes (`ZeroTables`) is
// `ZeroEmpty` (the peer's side, its remote declarations, its tokens; the rows of the queries
// answered, of a `ZeroSeqs` policy, or no byte where the policy keeps none; the query side; the answers to
// its liveliness interests) and holds no value at all zero bytes.
unsafe impl<P: crate::bounded::ZeroTables> ZeroEmpty for PeerTables<P> {}

/// The lines a description holds for one [`PeerTables`] in its own lines ([`PeerTables::places`]):
/// the tables' one key arena handle.
pub const PEER_TABLE_LINES: usize = 1;

/// The lines a plan lends one [`PeerTables`] of the lent policy, at most: its own lines and the
/// lines of the rows of the queries answered ([`PeerTables::finals_places`]).
pub const LENT_PEER_TABLE_LINES: usize = PEER_TABLE_LINES + 2;

impl PeerRows {
    /// The counts the lines of the tables' description are lent ([`PeerTables::lend_rows`]).
    pub const fn counts(&self) -> crate::bounded::RowCounts {
        crate::bounded::RowCounts::NONE.with(crate::bounded::RowCount::Finals, self.finals)
    }
}

impl<P: crate::bounded::LaidOut> PeerTables<P> {
    /// The description of tables at `at`: the tables' handle to the key arena, what a plan walks
    /// to lend a peer its tables (`PeerTables::lend_rows`).
    /// The bounds are stated after ([`Self::limit_to`]), zero
    /// bounds refusing everything until then.
    pub const fn places(at: usize) -> RegionLines<PEER_TABLE_LINES> {
        RegionLines::EMPTY.keys_at(at.wrapping_add(core::mem::offset_of!(Self, keys)))
    }

    /// The lines that lend the rows of the queries answered and those of the replies refused of them,
    /// the tables at `at`: for every plan.
    pub const fn finals_places(at: usize) -> [crate::bounded::SeqPlace; 2]
    where
        P: crate::bounded::Storage<RefusedReplies = crate::session_tables::Present>,
    {
        let finals = at.wrapping_add(core::mem::offset_of!(Self, finals));
        [
            FinalHolds::<P>::place(finals),
            FinalHolds::<P>::refused_place(finals),
        ]
    }
}

impl PeerTables<Lent> {
    /// The description of tables of the lent policy, the region's of the same tables and stages:
    /// the lines [`Self::lend_rows`] lends and [`Self::arena_bytes`] counts, from the tables'
    /// start.
    const LINES: RegionLines<LENT_PEER_TABLE_LINES> = {
        let [finals, refused] = Self::finals_places(0);
        RegionLines::EMPTY
            .with(&Self::places(0), 0)
            .seq(finals)
            .seq(refused)
    };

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
    /// without the tables being a value of their own. The rows of the queries answered are lent by
    /// the tables' description; the arena is laid out as its plan ([`Self::arena_bytes`]) counts
    /// it. Refused as `lent` is; the tables stay whole, those lent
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
        // SAFETY: the description is this type's: each line names a stage of these tables, which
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
        self.limit_to(limits);
        Ok(())
    }

    /// The bytes of an arena [`Self::lent`] takes for `rows`: its description's lines summed.
    /// `None` past the address space.
    pub const fn arena_bytes(rows: PeerRows) -> Option<usize> {
        crate::bounded::seq_bytes(Self::LINES.seq_lines(), &rows.counts())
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
/// ([`lend_peer_pools`]): one pool of each kind, which every face of the session shares. `N` is what
/// a number of them is counted in: a plan that keeps them for every shape of session keeps them
/// narrower than an address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeerPoolRows<N = usize> {
    /// The rows kept for the peers' keyexpr aliases (`SESSION_MAX_PEER_KEYEXPR_ALIASES`).
    pub aliases: N,
    /// The rows of their pool beside the kept ones, which the peers that declare more than was kept
    /// for each share ([`crate::row_pool::OWN_ROWS`]).
    pub shared_aliases: N,
    /// The rows kept for the peers' declarations of each kind (`SESSION_MAX_REMOTE_DECLS`): the
    /// subscribers, the queryables and the tokens each this many, in one pool the three share, and
    /// with `alloc` the repeats of the subscribers and of the queryables each this many, in one
    /// pool the two share, as a repeat is an id its kind's table holds.
    pub remote_decls: N,
    /// The rows of each of those two pools beside the kept ones, which the peers that declare more
    /// of a kind than was kept for each share ([`crate::row_pool::OWN_ROWS`]).
    pub shared_decls: N,
    /// The rows kept for the peers' subscriber interests (`SESSION_MAX_INBOUND_SUB_INTERESTS`);
    /// none in a build without `interest-future`.
    pub interests: N,
    /// The rows of their pool beside the kept ones, which the peers that ask more than was kept for
    /// each share ([`crate::row_pool::OWN_ROWS`]).
    pub shared_interests: N,
}

/// The kind of row of the peer's keyexpr aliases: a key's place and, where the region policy keeps
/// one, the key's delivery plan.
#[cfg(feature = "peer-row-pools")]
type AliasKind = Keyed<crate::id_map::PeerAliasRow<crate::bounded::Region>>;

/// The kind of row of the peer's subscribers, of its queryables and of its tokens.
#[cfg(feature = "peer-row-pools")]
type DeclarationKind = Keyed<crate::id_map::PeerDeclaration<Lent>>;

/// The kind of row of the repeats of the peer's subscribers or queryables: a table of the peer's
/// ids ([`crate::id_map::IdAliases`]), each bound to the id the application was told.
#[cfg(all(feature = "alloc", feature = "peer-row-pools"))]
type RepeatKind = Keyed<u64>;

impl PeerPoolRows {
    /// The bytes the rows of the aliases' pool take in an arena, past its head: none without
    /// `peer-row-pools`, whose tables keep their rows inline. `None` past the most rows a pool
    /// names, or the address space.
    pub const fn alias_bytes(&self) -> Option<usize> {
        #[cfg(feature = "peer-row-pools")]
        {
            RowSpace::<AliasKind>::row_bytes(self.alias_rows())
        }
        #[cfg(not(feature = "peer-row-pools"))]
        {
            Some(0)
        }
    }

    /// The rows of the pool of the peers' aliases: past what a pool names where the sum is past it.
    #[cfg(feature = "peer-row-pools")]
    const fn alias_rows(&self) -> usize {
        self.aliases.saturating_add(self.shared_aliases)
    }

    /// The rows of the one pool of the peers' subscribers, queryables and tokens: past what a pool
    /// names where the sum is past it.
    pub const fn decl_rows(&self) -> usize {
        self.remote_decls
            .saturating_mul(3)
            .saturating_add(self.shared_decls)
    }

    /// The rows of the one pool of the repeats, as [`Self::decl_rows`].
    #[cfg(feature = "peer-row-pools")]
    const fn repeat_rows(&self) -> usize {
        self.remote_decls
            .saturating_mul(2)
            .saturating_add(self.shared_decls)
    }

    /// The bytes the rows of the declarations' pools take in an arena, past their heads: that of the
    /// subscribers, the queryables and the tokens and, with `alloc`, that of the repeats. `None` past
    /// the most rows a pool names, or the address space. No bytes without `peer-row-pools`.
    pub const fn decl_bytes(&self) -> Option<usize> {
        #[cfg(feature = "peer-row-pools")]
        {
            #[cfg(feature = "alloc")]
            let repeats = RowSpace::<RepeatKind>::row_bytes(self.repeat_rows());
            #[cfg(not(feature = "alloc"))]
            let repeats = Some(0);
            sum_spans(&[
                RowSpace::<DeclarationKind>::row_bytes(self.decl_rows()),
                repeats,
            ])
        }
        #[cfg(not(feature = "peer-row-pools"))]
        {
            Some(0)
        }
    }

    /// The rows of the pool of the peers' subscriber interests: past what a pool names where the sum
    /// is past it.
    #[cfg(feature = "peer-row-pools")]
    const fn interest_rows(&self) -> usize {
        self.interests.saturating_add(self.shared_interests)
    }

    /// The bytes the rows of the interests' pool take in an arena, past its head: none without
    /// `interest-future` or `peer-row-pools`. `None` past the most rows a pool names, or the
    /// address space.
    pub const fn interest_bytes(&self) -> Option<usize> {
        #[cfg(all(
            feature = "declare-subscriber",
            feature = "interest-future",
            feature = "peer-row-pools"
        ))]
        {
            crate::pubsub::interest_row_bytes(self.interest_rows())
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

    /// The bytes the session's directory of where these rows lie takes in an arena, the pools'
    /// heads after it: one span, held once for the session, all the open writes of the pools; none
    /// without `peer-row-pools`.
    pub const fn directory_bytes(&self) -> Option<usize> {
        #[cfg(feature = "peer-row-pools")]
        {
            Some(DIRECTORY_SPAN)
        }
        #[cfg(not(feature = "peer-row-pools"))]
        {
            Some(0)
        }
    }

    /// The bytes an arena [`lend_peer_pools`] takes for these rows and their directory. `None`
    /// past the most rows a pool names, or the address space.
    pub const fn arena_bytes(&self) -> Option<usize> {
        sum_spans(&[self.row_bytes(), self.directory_bytes()])
    }

    /// The bytes the rows of every pool take in an arena, side by side, past the pools' heads.
    /// `None` as [`Self::arena_bytes`].
    const fn row_bytes(&self) -> Option<usize> {
        sum_spans(&[self.alias_bytes(), self.decl_bytes(), self.interest_bytes()])
    }

    /// The bytes [`lay_peer_pools`] is handed for the pools' rows, apart from the directory's span:
    /// with `beside`, those of pools whose slots lie beside one another, which take as many slots of
    /// each as the largest has. `None` as [`Self::arena_bytes`].
    pub const fn laid_bytes(&self, beside: bool) -> Option<usize> {
        if !beside {
            return self.row_bytes();
        }
        sum_spans(&[self.apart_bytes(), self.beside_bytes()])
    }

    /// The bytes of the rows of the pool that lies apart from those beside one another: the
    /// interests'.
    const fn apart_bytes(&self) -> Option<usize> {
        self.interest_bytes()
    }

    /// The slots of the pools beside one another, one of each to a slot of the column they make:
    /// the bytes from one to the next, how many there are, and how many hold the rows kept for each
    /// peer, past which every row is shared. What an open that commits its pages in parts leaves
    /// waiting (`leave_peer_pools`). None without `peer-row-pools`.
    pub const fn beside_slots(&self) -> (usize, usize, usize) {
        #[cfg(feature = "peer-row-pools")]
        {
            const fn longer(one: usize, other: usize) -> usize {
                if one > other {
                    one
                } else {
                    other
                }
            }
            (
                BESIDE_STEP,
                longer(self.alias_rows(), self.decl_rows()),
                longer(self.aliases, self.remote_decls.saturating_mul(3)),
            )
        }
        #[cfg(not(feature = "peer-row-pools"))]
        {
            (0, 0, 0)
        }
    }

    /// The slots of the pool that lies apart from those, the interests', up from the start of the
    /// pools' bytes ([`lay_peer_pools`]), as [`Self::beside_slots`] states them. None in a build that
    /// keeps no peer's Interest ([`KEEPS_INTEREST_ROWS`]).
    pub const fn apart_slots(&self) -> (usize, usize, usize) {
        #[cfg(all(
            feature = "declare-subscriber",
            feature = "interest-future",
            feature = "peer-row-pools"
        ))]
        {
            (
                crate::pubsub::INTEREST_SHAPE.slot(),
                self.interest_rows(),
                self.interests,
            )
        }
        #[cfg(not(all(
            feature = "declare-subscriber",
            feature = "interest-future",
            feature = "peer-row-pools"
        )))]
        {
            (0, 0, 0)
        }
    }

    /// The bytes of the slots of the pools beside one another ([`lies_beside`]): those of the repeats
    /// are fewer than the declarations', of which each is one.
    const fn beside_bytes(&self) -> Option<usize> {
        #[cfg(feature = "peer-row-pools")]
        {
            let (aliases, decls) = (self.alias_rows(), self.decl_rows());
            let rows = if aliases > decls { aliases } else { decls };
            if rows > crate::slot_map::MAX_CHAIN_SLOTS {
                return None;
            }
            crate::bounded::Arena::stride_bytes(rows, BESIDE_STEP)
        }
        #[cfg(not(feature = "peer-row-pools"))]
        {
            Some(0)
        }
    }
}

/// Which rows a table of a face that a peer writes takes (the row layer's,
/// [`crate::row_pool::PeerSlot`]).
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

    /// Where the keys of the rows the peers' declarations take lie.
    #[cfg(wz_token_lists)]
    pub(crate) fn declared_keys(&self) -> Option<crate::key_arena::postings::KeysAt> {
        const KEY_AT: usize =
            DeclarationKind::VALUE_AT + crate::id_map::PeerDeclaration::<Lent>::KEY_AT;
        let (first, step, rows) = self.slot(PeerSlot::Declarations)?.rows_at()?;
        // SAFETY: a row of the pool is a `DeclarationKind`'s (`peer_shape`), its key `KEY_AT` bytes into
        // it, in the block its slots lie in.
        Some(unsafe { crate::key_arena::postings::KeysAt::over(first.add(KEY_AT), step, rows) })
    }

    /// What the pool of `slot` holds now; nothing for a slot the build keeps none of.
    fn counts_of(&self, slot: PeerSlot) -> crate::slot_map::ChainCounts {
        self.slot(slot).map(SlotSpace::counts).unwrap_or_default()
    }

    /// What each pool holds now.
    fn counts(&self) -> PeerPoolCounts {
        PeerPoolCounts {
            aliases: self.counts_of(PeerSlot::Aliases),
            declarations: self.counts_of(PeerSlot::Declarations),
            repeats: self.counts_of(PeerSlot::Repeats),
            interests: self.counts_of(PeerSlot::Interests),
        }
    }
}

/// A row of a liveliness token, as the list of its key names it ([`tokens_on`]).
#[cfg(wz_token_lists)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenRow {
    /// The session's own, at this place of its table of entities.
    Own(usize),
    /// A peer's.
    Peer {
        /// The place of the face whose peer declared it ([`PeerTables::set_place`]).
        face: usize,
        /// The id its rows hold it under.
        id: u64,
        /// Whether it was told gone: its row stands for no token that is alive.
        gone: bool,
    },
}

/// The rows of the tokens that say `key`, in no order: the peers' of every face of the session whose
/// keys `keys` makes, and its own.
///
/// # Safety
/// No row of the session's tables is written, or let go of, while the rows are read.
#[cfg(wz_token_lists)]
pub unsafe fn tokens_on(keys: &crate::key_arena::LentKeys, key: &str) -> TokenRows {
    // SAFETY: the caller's.
    TokenRows::read(keys, keys.space().map(|keys| unsafe { keys.rows_on(key) }))
}

/// [`tokens_on`] of the key `key`, one of `keys`' that a row holds: its list is read from it, and the
/// arena is not searched for its text.
///
/// # Safety
/// As [`tokens_on`]'s.
#[cfg(wz_token_lists)]
pub(crate) unsafe fn tokens_of(
    keys: &crate::key_arena::LentKeys,
    key: &crate::key_arena::KeyRef,
) -> TokenRows {
    // SAFETY: the caller's.
    TokenRows::read(keys, keys.space().map(|keys| unsafe { keys.rows_of(key) }))
}

/// The walk of [`tokens_on`]: a type of its own, so whoever asks something of the rows of a key reads
/// them by one body.
#[cfg(wz_token_lists)]
pub struct TokenRows {
    space: crate::row_pool::RowSpace<DeclarationKind>,
    rows: Option<crate::key_arena::postings::KeyRows>,
}

#[cfg(wz_token_lists)]
impl TokenRows {
    fn read(
        keys: &crate::key_arena::LentKeys,
        rows: Option<crate::key_arena::postings::KeyRows>,
    ) -> Self {
        Self {
            space: crate::row_pool::lent_space::<DeclarationKind>(keys, PeerSlot::Declarations),
            rows,
        }
    }
}

#[cfg(wz_token_lists)]
impl Iterator for TokenRows {
    type Item = TokenRow;

    #[inline(never)]
    fn next(&mut self) -> Option<TokenRow> {
        use crate::key_arena::postings::PostingKind;
        for (name, posting) in self.rows.as_mut()? {
            let PostingKind::Token = posting.kind;
            let Some((own, at)) = name.place() else {
                continue;
            };
            if own {
                return Some(TokenRow::Own(usize::from(at)));
            }
            // SAFETY: a list names rows that stand, which the walk's maker keeps as they are.
            if let Some((id, row)) = unsafe { self.space.at(at) } {
                return Some(TokenRow::Peer {
                    face: usize::from(posting.face),
                    id,
                    gone: row.said.is_gone(),
                });
            }
        }
        None
    }
}

/// What each pool a session lent its peers' rows in holds now ([`peer_pool_counts`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PeerPoolCounts {
    /// The peers' aliases.
    pub aliases: crate::slot_map::ChainCounts,
    /// The peers' subscribers, queryables and tokens.
    pub declarations: crate::slot_map::ChainCounts,
    /// The repeats of the peers' subscribers and queryables; nothing without `alloc`.
    pub repeats: crate::slot_map::ChainCounts,
    /// The peers' subscriber interests; nothing without `interest-future`.
    pub interests: crate::slot_map::ChainCounts,
}

/// How the rows of the pool at `place` of a session's directory ([`PeerSlot::index`]) are laid
/// out: none for a slot the build keeps none of.
#[cfg(feature = "peer-row-pools")]
const fn peer_shape(place: usize) -> Option<crate::row_pool::RowShape> {
    use crate::row_pool::RowKind;
    match place {
        0 => Some(*AliasKind::SHAPE),
        1 => Some(*DeclarationKind::SHAPE),
        #[cfg(feature = "alloc")]
        2 => Some(*RepeatKind::SHAPE),
        #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
        3 => Some(*crate::pubsub::INTEREST_SHAPE),
        _ => None,
    }
}

/// [`peer_shape`] of each place, as the one body that lends them all reads it: no address among
/// them, which a loader would write.
#[cfg(feature = "peer-row-pools")]
static PEER_SHAPES: [Option<crate::row_pool::RowShape>; PeerSlot::COUNT] =
    [peer_shape(0), peer_shape(1), peer_shape(2), peer_shape(3)];

/// Whether the pool at `place` is one of those a peer's declaration takes a row each of, whose
/// slots an open may lay beside one another ([`lay_peer_pools`]): the aliases', that of the
/// subscribers, the queryables and the tokens, and that of the repeats, whose rows an open that
/// commits its pages in parts would else commit whole.
#[cfg(feature = "peer-row-pools")]
const fn lies_beside(place: usize) -> bool {
    place < 3
}

/// The bytes of one slot of each pool that lies beside the others ([`lies_beside`]).
#[cfg(feature = "peer-row-pools")]
const BESIDE_STEP: usize = {
    let (mut bytes, mut place) = (0, 0);
    while place < PeerSlot::COUNT {
        if let Some(shape) = peer_shape(place) {
            if lies_beside(place) {
                bytes += beside_slot(&shape);
            }
        }
        place += 1;
    }
    assert!(bytes <= i32::MAX as usize, "a few rows");
    bytes
};

/// The bytes a slot of `shape`'s rows takes beside those of other pools: aligned for any of them.
#[cfg(feature = "peer-row-pools")]
const fn beside_slot(shape: &crate::row_pool::RowShape) -> usize {
    shape.slot().next_multiple_of(crate::slot_map::MARK_BYTES)
}

/// How many pools [`lend_peer_pools`] lends: the places with a shape.
#[cfg(feature = "peer-row-pools")]
const PEER_POOLS: usize = {
    let mut pools = 0;
    let mut place = 0;
    while place < PeerSlot::COUNT {
        if peer_shape(place).is_some() {
            pools += 1;
        }
        place += 1;
    }
    pools
};

/// The bytes of the session's directory of its pools.
#[cfg(feature = "peer-row-pools")]
const DIRECTORY: usize =
    core::mem::size_of::<PeerSpaces>().next_multiple_of(crate::bounded::ARENA_ALIGN);

/// The bytes of the directory and of the pools' heads after it, one span.
#[cfg(feature = "peer-row-pools")]
const DIRECTORY_SPAN: usize = DIRECTORY + PEER_POOLS * crate::slot_map::CHAIN_HEAD_BYTES;

#[cfg(feature = "peer-row-pools")]
impl PeerPoolRows {
    /// The rows of the pool at each place of a session's directory.
    const fn rows_at(&self) -> [usize; PeerSlot::COUNT] {
        [
            self.alias_rows(),
            self.decl_rows(),
            self.repeat_rows(),
            self.interest_rows(),
        ]
    }
}

/// Lend the pools `rows` states from `arena`, the bytes [`PeerPoolRows::arena_bytes`] counts: the
/// directory of where they lie, which `keys`, the session's key arena, names from then on and every
/// table of every face reaches its rows through; then the pools' heads side by side, all that is
/// written of the pools here; then their rows (the aliases', the declarations' and the
/// interests'). `lone`: one peer's tables are all that share them, and no other peer comes beside it
/// while the session stands, so it is lent every row; one of several, and each member of a group,
/// leaves some of them to the others ([`crate::row_pool`]). Refused, what was lent so far going back
/// with the arena, when the arena has not the room or a count is past what a pool names. Nothing to
/// lend without `peer-row-pools`, whose tables keep what the peers write inline.
#[cfg(feature = "peer-row-pools")]
pub fn lend_peer_pools(
    arena: &mut Arena,
    keys: KeySpace,
    rows: PeerPoolRows,
    lone: bool,
) -> Result<(), LendRefused> {
    let at = arena.lend_span(Some(DIRECTORY_SPAN))?;
    // SAFETY: the span was just lent, to this alone, of the arena's memory.
    unsafe { lend_rows_named_at(at, arena, keys, rows, lone, None) }
}

/// [`lend_peer_pools`] with its directory and the pools' heads written at `at` and the rows alone
/// lent from `arena`: with `beside` those of the pool that lies apart, the slots of the others
/// lying down from there ([`lies_beside`]).
///
/// # Safety
/// `at` is `DIRECTORY_SPAN` bytes on [`ARENA_ALIGN`](crate::bounded::ARENA_ALIGN), lent to nothing
/// else and alive as long as `arena`'s memory; `beside` is the end of the bytes
/// `PeerPoolRows::beside_bytes` counts, on that alignment, lent and alive as those are.
#[cfg(feature = "peer-row-pools")]
unsafe fn lend_rows_named_at(
    at: core::ptr::NonNull<u8>,
    arena: &mut Arena,
    keys: KeySpace,
    rows: PeerPoolRows,
    lone: bool,
    beside: Option<core::ptr::NonNull<u8>>,
) -> Result<(), LendRefused> {
    // The directory holds each pool at its slot's place, the places in the slots' order.
    const {
        assert!(
            PeerSlot::Aliases.index() == 0
                && PeerSlot::Declarations.index() == 1
                && PeerSlot::Repeats.index() == 2
                && PeerSlot::Interests.index() == 3
                && PeerSlot::COUNT == 4,
            "the directory's places are the slots' order"
        )
    };
    const HEAD: usize = crate::slot_map::CHAIN_HEAD_BYTES;
    const {
        assert!(
            core::mem::align_of::<PeerSpaces>() <= crate::bounded::ARENA_ALIGN,
            "the directory asks for more alignment than an arena's spans start on"
        )
    };
    let spaces = at.cast::<PeerSpaces>();
    // SAFETY: `DIRECTORY` bytes into the caller's span, `DIRECTORY_SPAN` long.
    let mut head = unsafe { at.add(DIRECTORY) };
    // SAFETY: the directory lies at the span's start; its slots are an array, so its first slot
    // and the `PeerSlot::COUNT` after it are each one slot further.
    let mut slot = unsafe { addr_of_mut!((*spaces.as_ptr()).slots).cast::<SlotSpace>() };
    // The first slot of the next pool beside the others: a slot of each lies under the end of their
    // bytes where they have one, and no slot is reached where they have none.
    let mut first = beside.map(|end| end.as_ptr().wrapping_sub(BESIDE_STEP));
    // One body lends every slot's pool, its shape and rows read as data, and writes it in its
    // place in the directory, so the open holds one call however many kinds the build keeps and
    // builds no copy of the directory to move.
    for (place, (shape, count)) in PEER_SHAPES.iter().zip(rows.rows_at()).enumerate() {
        let space = match shape {
            None => SlotSpace::NONE,
            // SAFETY: `head` is the next unlent head of the span above, which holds one for each
            // of the `PEER_POOLS` places with a shape: `HEAD` bytes, a span's multiple from a
            // span's start so aligned to `ARENA_ALIGN`, lent to no other pool and alive as long as
            // the arena's memory. Stepping past it lands at most at the span's end. The slots of a pool
            // beside the others are the caller's, under an end past the arena's start and so not
            // null, a slot of each pool to a step.
            Some(shape) => unsafe {
                let space = match &mut first {
                    Some(first) if lies_beside(place) => {
                        const DOWN: i32 = (BESIDE_STEP as i32).wrapping_neg();
                        let slots = core::ptr::NonNull::new_unchecked(*first);
                        *first = first.wrapping_add(beside_slot(shape));
                        SlotSpace::over(head, slots, DOWN, shape, count)
                    }
                    _ => SlotSpace::lent_at(head, arena, shape, count)?,
                };
                head = head.add(HEAD);
                // The rows past those each pool keeps for each table.
                let shared = match place {
                    0 => rows.shared_aliases,
                    1 | 2 => rows.shared_decls,
                    _ => rows.shared_interests,
                };
                space.share(shared, lone);
                space
            },
        };
        // SAFETY: `slot` is the slot at `place` of the directory, which lies at the span's start,
        // aligned to `ARENA_ALIGN` (at least its own, checked above) and lent to nothing else; a
        // slot is written once, and nothing reads the directory before `keep_peer_rows` below.
        // Stepping past the last slot lands at the directory's end.
        unsafe {
            slot.write(space);
            slot = slot.add(1);
        }
    }
    // SAFETY: every slot of the directory was written above; it lives as long as the arena's
    // memory, which outlives every key arena and table made from it (`Arena::over`).
    unsafe { keys.keep_peer_rows(spaces) };
    Ok(())
}

/// Nothing to lend: a build without `peer-row-pools` keeps what the peers write inline in each
/// face's tables.
#[cfg(not(feature = "peer-row-pools"))]
pub fn lend_peer_pools(
    arena: &mut Arena,
    keys: KeySpace,
    rows: PeerPoolRows,
    lone: bool,
) -> Result<(), LendRefused> {
    let _ = (arena, keys, rows, lone);
    Ok(())
}

/// [`lend_peer_pools`] of `lone` in `laid`, where the plan the arena was reserved by laid the pools `rows`
/// states out: the directory and the pools' heads at `directory`, of the bytes
/// [`PeerPoolRows::directory_bytes`] counts, and the rows in the `bytes` at `at`, which
/// [`PeerPoolRows::laid_bytes`] of `beside` does, so what an open writes lies apart from the rows it
/// does not. With `beside` the slots of the pools a declaration takes a row of lie beside one
/// another, down from the end of those bytes, so what a peer declares first is written on one page,
/// the one what lies past them starts on, and not on one a pool. A smaller pool then takes a slot
/// of address, and no page, for each row of the largest past its own.
/// Nothing is refused, by that plan, and the open that lays the pools out has no refusal past its
/// take. Out of line, so every open calls the one body.
#[cfg(feature = "peer-row-pools")]
#[inline(never)]
pub fn lay_peer_pools(
    laid: &Laid,
    directory: At,
    (at, bytes): (At, usize),
    keys: KeySpace,
    rows: PeerPoolRows,
    beside: bool,
    lone: bool,
) {
    debug_assert!(
        rows.laid_bytes(beside).is_some_and(|whole| whole <= bytes),
        "the plan laid out the pools' rows"
    );
    let named = laid.span(directory, DIRECTORY_SPAN);
    let under = match rows.beside_bytes() {
        Some(under) if beside => under,
        _ => 0,
    };
    // SAFETY: the plan laid the directory's span and the rows' out for the pools alone, each
    // on an arena's alignment, in the arena the rows lie in; the end is that of the rows' bytes.
    let lent = unsafe {
        let end = beside.then(|| laid.span(at, bytes).add(bytes));
        let mut apart = laid.arena_at(at, bytes.saturating_sub(under));
        lend_rows_named_at(named, &mut apart, keys, rows, lone, end)
    };
    debug_assert!(lent.is_ok(), "the span its plan laid out holds the pools");
}

/// Leave the slots of the pools `keys`, a session's key arena, names, to be committed as a peer
/// first reaches them: those that lie beside one another as `beside` says, one count for them all, as
/// a slot of one lies in the pages of the others', and those of the pool that lies apart as `apart`
/// does. Before any peer takes a row.
///
/// # Safety
/// `beside` is what [`OpenCommit::column_down`](wz_heap::late_commit::OpenCommit::column_down)
/// handed back of the slots [`PeerPoolRows::beside_slots`] counts, down from the end of the bytes
/// [`lay_peer_pools`] was handed with `beside`, and `apart` what
/// [`OpenCommit::column`](wz_heap::late_commit::OpenCommit::column) did of those
/// [`PeerPoolRows::apart_slots`] counts, up from the start of those bytes; or either a column
/// committed whole.
#[cfg(all(feature = "peer-row-pools", wz_rows_late))]
pub unsafe fn leave_peer_pools(
    keys: KeySpace,
    beside: wz_heap::late_commit::LateRows,
    apart: wz_heap::late_commit::LateRows,
) {
    let left = keys.peer_rows(|spaces| {
        for (place, space) in spaces.slots.iter().enumerate() {
            let late = if lies_beside(place) { beside } else { apart };
            // SAFETY: the caller's.
            unsafe { space.leave(late) };
        }
    });
    debug_assert!(left.is_some(), "the pools were laid out");
}

/// No pools to leave: a build without `peer-row-pools` keeps what the peers write inline.
///
/// # Safety
/// None is asked: nothing is read or written.
#[cfg(all(not(feature = "peer-row-pools"), wz_rows_late))]
pub unsafe fn leave_peer_pools(
    keys: KeySpace,
    beside: wz_heap::late_commit::LateRows,
    apart: wz_heap::late_commit::LateRows,
) {
    let _ = (keys, beside, apart);
}

/// Nothing to lay out: as [`lend_peer_pools`] of this build.
#[cfg(not(feature = "peer-row-pools"))]
pub fn lay_peer_pools(
    laid: &Laid,
    directory: At,
    (at, bytes): (At, usize),
    keys: KeySpace,
    rows: PeerPoolRows,
    beside: bool,
    lone: bool,
) {
    let _ = (laid, directory, at, bytes, keys, rows, beside, lone);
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

/// The bound `peer` of one peer, held to `session`, the bound of all of its session's peers
/// together, where the policy keeps the peer's rows in the tables themselves
/// ([`Storage::PEER_ROWS_INLINE`]): the session's pools, which count that bound for the faces that
/// share them, count nothing for such tables. A build whose bound of a peer is one value reads and
/// compares nothing: its tables lay out no more rows than its session's bound
/// ([`crate::caps::INLINE_REMOTE_DECLS`] and its kin).
fn bound_of_a_peer<P: Storage, L, const HELD: usize>(
    peer: Limited<L, HELD>,
    session: Quota,
) -> Limited<L, HELD>
where
    L: LimitSpec<Value = Quota>,
{
    if const { !P::PEER_ROWS_INLINE || L::DOMAIN.is_singleton() } {
        return peer;
    }
    // A number under one the domain holds is inside it, so the tighter is never refused.
    Limited::select(peer.get().tighter(session)).unwrap_or(peer)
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
        self.reply_bounds = ReplyBounds::of(limits);
        if let Some(finals) = <P::PeerStages as Presence>::get_mut(&mut self.finals) {
            finals.limit_to(limits.max_pending_finals_held());
        }
        self.queries.limit_query_sizes_to(
            limits.query_parameters_max_bytes_held(),
            limits.query_attachment_max_bytes_held(),
        );
        self.subscribers
            .limit_aliases_to(bound_of_a_peer::<P, _, _>(
                limits.max_peer_keyexpr_aliases_held(),
                limits.session_max_peer_keyexpr_aliases(),
            ));
        #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
        self.subscribers
            .limit_interests_to(bound_of_a_peer::<P, _, _>(
                limits.max_inbound_sub_interests_held(),
                limits.session_max_inbound_sub_interests(),
            ));
        let remote_decls = bound_of_a_peer::<P, _, _>(
            limits.max_remote_decls_held(),
            limits.session_max_remote_decls(),
        );
        let keys = limits.max_keyexpr_bytes_held();
        self.subscribers.limit_keys_to(keys);
        // Each kind is held to the session's bound apart, as each preset bounds its own map.
        for kind in [DeclKind::Subscriber, DeclKind::Queryable, DeclKind::Token] {
            self.remote.limit_to(kind, remote_decls);
            self.remote.limit_keys_to(kind, keys);
        }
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
    /// keeps itself are kept. Nothing where the keys name no space, as in a set that was handed
    /// none yet: no row was lent through them.
    fn release_rows(&mut self) {
        if !self.keys.lends_rows() {
            return;
        }
        self.subscribers.release(&self.keys);
        self.remote.release_all(&self.keys);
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
        let keys = &self.keys;
        self.remote.kind_mut::<kinds::Subscriber>().forget(keys);
        self.remote.kind_mut::<kinds::Queryable>().forget(keys);
        self.remote.kind_mut::<kinds::Token>().forget(keys);
        if let Some(finals) = <P::PeerStages as Presence>::get_mut(&mut self.finals) {
            finals.clear();
        }
    }
}

/// What the peer declared and asked, handed over to another reader of its link: a relay of the
/// peer's declarations, written by the one writer of the declarations a node relays.
#[cfg(feature = "declare-relay")]
impl<P: Storage> PeerTables<P> {
    /// What the peer declared and asked ([`Self::say_again`]), and the tables keep none of it
    /// ([`Self::forget_said`]): what a reader that takes the face's link over from the session is
    /// handed, so that each of these has one holder, as the session's router is a face whose peer
    /// spoke to the session first.
    pub fn hand_over(
        &mut self,
        form: crate::policy::DeclareQosExt,
    ) -> alloc::vec::Vec<crate::network_message::NetworkMessage> {
        let said = self.say_again(form);
        self.forget_said();
        said
    }

    /// Keep nothing of what the peer declared and asked ([`Self::say_again`]). What the tables keep
    /// of the session's own side (its id space, its zid) and the queries the peer is owed stay.
    pub fn forget_said(&mut self) {
        let keys = &self.keys;
        self.subscribers.forget_aliases(keys);
        #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
        self.subscribers.forget_interests(keys);
        for kind in [DeclKind::Subscriber, DeclKind::Queryable, DeclKind::Token] {
            self.remote.forget(keys, kind);
        }
        self.remote.final_forgotten();
    }

    /// What the peer declared and asked, as the messages that say each of it again, under `form`:
    /// its keyexpr aliases first, so a later message of the peer's
    /// that names one is read by whoever reads these; each entity it declared, named by its whole
    /// key and by the id it declared it under; the FUTURE half of each subscriber Interest it
    /// asked, whose CURRENT half was answered; and the end of its initial declarations where it
    /// sent one. Rows that missed a declaration of the peer's hand over an entity on every key in
    /// its place, as they reach every key themselves.
    pub fn say_again(
        &self,
        form: crate::policy::DeclareQosExt,
    ) -> alloc::vec::Vec<crate::network_message::NetworkMessage> {
        use crate::lent_control::LentDeclaration;
        use crate::network_message::NetworkMessage;
        const KINDS: [DeclKind; 3] = [DeclKind::Subscriber, DeclKind::Queryable, DeclKind::Token];
        let keys = &self.keys;
        let mut said = alloc::vec::Vec::new();
        // A text too long for a declaration was never kept: nothing fails here that the peer's
        // own declaration did not pass.
        let mut declare = |what: LentDeclaration<'_>| {
            if let Ok(declare) = what.written_as(form).read_back() {
                said.push(NetworkMessage::Declare(alloc::boxed::Box::new(declare)));
            }
        };
        for (key, suffix) in self.subscribers.alias_entries(keys) {
            if let Some(mapping_id) = core::num::NonZero::new(crate::wire_id::declared_expr_id(key))
            {
                declare(LentDeclaration::Keyexpr { mapping_id, suffix });
            }
        }
        for kind in KINDS {
            // Rows that missed a declaration reach every key (`RemoteDeclPeer::misses`): the
            // router is handed an entity on every key in their place, so it sends the face what the
            // session would have. It is declared under the id the routing core keeps for itself
            // (`zenoh/src/net/runtime/mod.rs` @ `0 is reserved for routing core`), which no peer
            // declares under. A token missed answers no write and is handed over as nothing.
            let every =
                (kind != DeclKind::Token && self.remote.misses(kind)).then_some((0, "**", false));
            for (id, text, complete) in every
                .into_iter()
                .chain(self.remote.iter_declared_info(keys, kind))
            {
                let id = crate::declare::remote::wire_entity_id(id);
                let (mapping_id, suffix) = (0, Some(text));
                declare(match kind {
                    DeclKind::Subscriber => LentDeclaration::Subscriber {
                        id,
                        mapping_id,
                        suffix,
                    },
                    DeclKind::Queryable => LentDeclaration::Queryable {
                        id,
                        mapping_id,
                        suffix,
                        info: crate::queryable_info::QueryableInfo::local(complete),
                    },
                    DeclKind::Token => LentDeclaration::Token {
                        id,
                        mapping_id,
                        suffix,
                    },
                });
            }
        }
        if self.remote.initial_declarations_final() {
            declare(LentDeclaration::FinalReply {
                interest_id: crate::extbound::INITIAL_INTEREST_ID,
            });
        }
        #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
        for (id, key, aggregate) in self.subscribers.interests_held(keys) {
            // One that named no key is handed over with none, as the peer asked it.
            if let Ok(interest) = crate::interest_build::build_interest_composed(
                id,
                crate::interest_build::InterestKinds::SUBSCRIBERS,
                false,
                true,
                aggregate,
                key.map(|key| (0, Some(key))),
            ) {
                said.push(NetworkMessage::Interest(interest));
            }
        }
        said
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
            interests: 1,
            ..PeerPoolRows::default()
        };
        assert_eq!(
            rows.interest_bytes().is_some_and(|bytes| bytes > 0),
            KEEPS_INTEREST_ROWS
        );
    }

    /// Tables that keep a peer's rows in themselves hold no more than their session does of all its
    /// peers: each bound the session states the tighter is the peer's, one it states the wider
    /// leaves the peer's own. Turned red by a kind left at the peer's own bound, or by a peer's own
    /// bound widened to the session's.
    #[test]
    fn tables_of_their_own_rows_are_held_to_the_sessions_bounds() {
        use crate::limits::{MaxPeerKeyexprAliases, MaxRemoteDecls, SessionLimits};

        if MaxPeerKeyexprAliases::DOMAIN.is_singleton() || MaxRemoteDecls::DOMAIN.is_singleton() {
            // A build of one value states no other bound.
            return;
        }
        for (own, session, held) in [(4, 2, 2), (2, 4, 2), (3, 3, 3)] {
            let (own, session, held) = (
                Quota::at_most(own),
                Quota::at_most(session),
                Quota::at_most(held),
            );
            let mut limits = SessionLimits::defaults();
            for stated in [
                limits.select_max_peer_keyexpr_aliases(own),
                limits.select_max_remote_decls(own),
                limits.select_max_inbound_sub_interests(own),
                limits.select_session_max_peer_keyexpr_aliases(session),
                limits.select_session_max_remote_decls(session),
                limits.select_session_max_inbound_sub_interests(session),
            ] {
                stated.expect("a few are inside the domain");
            }
            let mut tables: PeerTables<Static> = PeerTables::default();
            tables.limit_to(&limits);
            assert_eq!(tables.subscribers.alias_quota().get(), held);
            for kind in [DeclKind::Subscriber, DeclKind::Queryable, DeclKind::Token] {
                assert_eq!(tables.remote.quota(kind).get(), held, "{kind:?}");
            }
            #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
            assert_eq!(tables.subscribers.interest_quota().get(), held);

            // CONTROL: rows that grow are bounded by no count of the session's.
            #[cfg(all(feature = "alloc", not(feature = "bounded-heapless")))]
            {
                let mut grown: PeerTables<crate::bounded::Heap> = PeerTables::default();
                grown.limit_to(&limits);
                assert_eq!(grown.subscribers.alias_quota().get(), own);
            }
        }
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
                tables.remote_subscribers().quota().get(),
                tables.remote_queryables().quota().get(),
                tables.tokens().quota().get(),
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
                    None::<&crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
                    (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
                );
                subscribers.dispatch_declare(
                    tables.remote_subscribers_mut(),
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
                    tables.remote_subscribers().declared_count(),
                    tables.remote_subscribers().refusals(),
                ),
                (2, round + 1, 2, round + 1),
                "round {round}: two held and the third refused, the counts kept across a forget"
            );
            tables.forget_peer();
        }
    }

    /// A key the peer declares has its delivery plan in its alias's row on a policy that keeps
    /// plans, none on one that keeps none: the plan comes with the alias, a new one for a key
    /// declared again under the same id, which names no row until it is read, and goes with the
    /// alias when it is undeclared. Turned red by an alias row that carries no plan where the
    /// policy keeps one, or a plan that outlives its alias.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "storage-profile"
    ))]
    #[test]
    fn a_peers_alias_carries_its_keys_plan_and_takes_it_away() {
        use crate::session_tables::Presence;
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        fn declare(tables: &mut PeerTables, body: DeclareOwnedVariant) {
            tables.subscribers.absorb_declare(
                &tables.keys,
                &body,
                None::<&crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
                (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
            );
        }

        let kept = <<crate::bounded::Profile as Storage>::PlanPresence as Presence>::KEPT;
        let mut tables = PeerTables::new();
        declare(
            &mut tables,
            DeclareOwnedVariant::CodecZenohDeclKexpr(fx::decl_kexpr(1, "k/1")),
        );
        assert_eq!(
            tables.subscribers.alias_plan(&tables.keys, 1).is_some(),
            kept,
            "the alias's row carries its key's plan where the policy keeps one"
        );
        declare(
            &mut tables,
            DeclareOwnedVariant::CodecZenohDeclKexpr(fx::decl_kexpr(1, "k/one")),
        );
        assert_eq!(
            tables.subscribers.alias_plan(&tables.keys, 1).is_some(),
            kept
        );
        declare(
            &mut tables,
            DeclareOwnedVariant::CodecZenohUndeclKexpr(fx::undecl_kexpr(1)),
        );
        assert!(
            tables.subscribers.alias_plan(&tables.keys, 1).is_none(),
            "the plan goes with its alias"
        );
    }

    /// Each kind the peer declares is held to its own quota, as each preset bounds each kind's
    /// map apart: tokens filling theirs leave the subscribers all of their room. Turned red by the
    /// kinds counted against one quota (the subscribers declared after the tokens refused).
    #[cfg(all(feature = "alloc", feature = "codec-declare"))]
    #[test]
    fn tokens_up_to_their_quota_leave_the_subscribers_their_room() {
        use crate::limit_binding::{LimitSpec, Quota};
        use crate::limits::{MaxRemoteDecls, SessionLimits};
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        let mut limits = SessionLimits::defaults();
        let decls = limits.select_max_remote_decls(Quota::at_most(2));
        if MaxRemoteDecls::DOMAIN.is_singleton() {
            assert!(decls.is_err(), "a build of one value refuses two");
            return;
        }
        decls.expect("two is inside the domain");
        let mut tables = PeerTables::new();
        tables.limit_to(&limits);
        let mut tokens = crate::declare::liveliness_subscriber::LivelinessSubscriberTable::<
            crate::declare::liveliness_sample::BoxedLivelinessSampleSink,
        >::default();
        let mut subscribers = crate::declare::subscriber::RemoteSubscriberTable::<
            crate::decl_sink::BoxedDeclSink,
            crate::decl_sink::BoxedUndeclSink,
        >::default();
        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        for id in 1..=3u64 {
            let key = std::format!("room/token/{id}");
            tokens.dispatch_declare(
                tables.tokens_mut(),
                &DeclareOwnedVariant::CodecZenohDeclToken(fx::decl_token(id, 0, Some(&key))),
                &none,
            );
        }
        assert_eq!(
            (tables.tokens().count(), tables.tokens().refusals()),
            (2, 1),
            "CONTROL: the tokens are held to their quota"
        );
        for id in 1..=2u64 {
            let key = std::format!("room/subscriber/{id}");
            subscribers.dispatch_declare(
                tables.remote_subscribers_mut(),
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
                tables.remote_subscribers().declared_count(),
                tables.remote_subscribers().refusals(),
            ),
            (2, 0),
            "a kind of tokens at its quota takes none of the subscribers' room"
        );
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
                tables.remote_subscribers().key_quota().get(),
                tables.remote_queryables().key_quota().get(),
                tables.tokens().key_quota().get(),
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
                    None::<&crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
                    (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
                );
                subscribers.dispatch_declare(
                    tables.remote_subscribers_mut(),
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
                    tables.remote_subscribers().declared_count(),
                    tables.remote_subscribers().refusals(),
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
        assert_eq!(tables.remote_subscribers().declared_count(), 0);
        assert_eq!(tables.remote_queryables().declared_count(), 0);
        assert_eq!(tables.tokens().count(), 0);
    }
    /// What a set of the peer's tables holds, in a stated order: its aliases, its subscribers, its
    /// queryables with their completeness, its tokens, and whether it ended its initial
    /// declarations.
    #[cfg(all(
        feature = "declare-relay",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token"
    ))]
    #[allow(clippy::type_complexity)]
    fn held_by(
        tables: &PeerTables,
    ) -> (
        std::vec::Vec<(u64, std::string::String)>,
        std::vec::Vec<(u64, std::string::String)>,
        std::vec::Vec<(u64, std::string::String, bool)>,
        std::vec::Vec<(u64, std::string::String)>,
        bool,
    ) {
        use std::string::ToString;
        let mut aliases: std::vec::Vec<_> = tables
            .subscribers
            .alias_entries(&tables.keys)
            .map(|(id, key)| (id, key.to_string()))
            .collect();
        let mut subscribers: std::vec::Vec<_> = tables
            .remote_subscribers()
            .iter_declared()
            .map(|(id, key)| (id, key.to_string()))
            .collect();
        let mut queryables: std::vec::Vec<_> = tables
            .remote_queryables()
            .iter_declared_info()
            .map(|(id, key, complete)| (id, key.to_string(), complete))
            .collect();
        let mut tokens: std::vec::Vec<_> = tables
            .tokens()
            .iter()
            .map(|(id, key)| (id, key.to_string()))
            .collect();
        aliases.sort();
        subscribers.sort();
        queryables.sort();
        tokens.sort();
        (
            aliases,
            subscribers,
            queryables,
            tokens,
            tables.remote_subscribers().initial_declarations_final(),
        )
    }

    /// `tables` read `messages` of their peer, each by the table of its kind.
    #[cfg(all(
        feature = "declare-relay",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token"
    ))]
    fn hear(tables: &mut PeerTables, messages: &[crate::network_message::NetworkMessage]) {
        use crate::network_message::NetworkMessage;
        use crate::transport_profile::owned::DeclareOwnedVariant;

        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        let mut queryables = crate::declare::queryable::RemoteQueryableTable::<
            crate::decl_sink::BoxedDeclSink,
            crate::decl_sink::BoxedUndeclSink,
        >::default();
        for message in messages {
            let NetworkMessage::Declare(declare) = message else {
                continue;
            };
            match &declare.body {
                DeclareOwnedVariant::CodecZenohDeclKexpr(_) => {
                    tables.subscribers.absorb_declare(
                        &tables.keys,
                        &declare.body,
                        None::<&crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
                        (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
                    );
                }
                DeclareOwnedVariant::CodecZenohDeclQueryable(_) => {
                    queryables.dispatch_declare(
                        tables.remote_queryables_mut(),
                        &declare.body,
                        &none,
                    );
                }
                DeclareOwnedVariant::CodecZenohDeclToken(_) => {
                    let mut news = crate::declare::liveliness_subscriber::TokenNews::default();
                    tables
                        .tokens_mut()
                        .take_token(&declare.body, &none, false, &mut news);
                }
                _ => {}
            }
        }
        crate::declare::subscriber::RemoteSubscriberTable::<
            crate::decl_sink::BoxedDeclSink,
            crate::decl_sink::BoxedUndeclSink,
        >::default()
        .dispatch_messages(tables.remote_subscribers_mut(), messages, &none);
    }

    /// A peer's declarations handed over are said again whole and the tables keep none of them:
    /// read by another set of tables, the messages hold what the first set held (an alias, each
    /// entity by its id and key, a queryable's completeness, the end of the initial
    /// declarations), and the first keeps none of it. Tables of a peer that declared nothing hand
    /// over nothing.
    #[cfg(all(
        feature = "declare-relay",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token"
    ))]
    #[test]
    fn a_peers_declarations_handed_over_are_said_again_and_kept_no_more() {
        use crate::network_message::NetworkMessage;
        use crate::policy::DeclareQosExt;
        use std::string::ToString;

        let mut silent: PeerTables = PeerTables::default();
        assert!(
            silent.hand_over(DeclareQosExt::Stamped).is_empty(),
            "a peer that declared nothing hands over nothing"
        );

        let queryable = fx::stamped(fx::declare(fx::decl_queryable_with_info(
            2,
            0,
            Some("lab/q"),
            true,
            0,
        )));
        let declared: std::vec::Vec<NetworkMessage> = [
            fx::declare_envelope_decl_kexpr(fx::decl_kexpr(7, "lab/alias")),
            fx::declare_envelope_decl_subscriber(fx::decl_subscriber(1, 0, Some("lab/sub"))),
            queryable,
            fx::declare_envelope_decl_token(fx::decl_token(3, 0, Some("lab/tok"))),
            fx::declare_envelope_decl_final_with_interest(crate::extbound::INITIAL_INTEREST_ID),
        ]
        .into_iter()
        .map(|declare| NetworkMessage::Declare(std::boxed::Box::new(declare)))
        .collect();
        let mut first: PeerTables = PeerTables::default();
        hear(&mut first, &declared);
        let before = held_by(&first);
        assert_eq!(
            before,
            (
                std::vec![(7, "lab/alias".to_string())],
                std::vec![(1, "lab/sub".to_string())],
                std::vec![(2, "lab/q".to_string(), true)],
                std::vec![(3, "lab/tok".to_string())],
                true,
            ),
            "CONTROL: the first tables hold what the peer declared"
        );

        let said = first.hand_over(DeclareQosExt::Stamped);
        assert_eq!(
            held_by(&first),
            (std::vec![], std::vec![], std::vec![], std::vec![], false),
            "the tables keep nothing they handed over, the end of the initial declarations too"
        );
        let mut second: PeerTables = PeerTables::default();
        hear(&mut second, &said);
        assert_eq!(
            held_by(&second),
            before,
            "what was handed over says every declaration again"
        );
        assert!(
            first.hand_over(DeclareQosExt::Stamped).is_empty(),
            "handed over again, the tables say nothing"
        );
    }

    /// Rows that missed a declaration of the peer's, refused past their quota, hand over an entity
    /// on every key of each kind they missed, under the id no peer declares under: read by another
    /// set of tables, what the second holds reaches what the first rows reached, so the router
    /// that holds the face sends it what the session would have. A kind the rows missed nothing of
    /// hands over no such entity. The CONTROL is the same declarations handed over by rows of room
    /// enough. Turned red by a hand-over that says the held rows alone (`PeerTables::hand_over`).
    #[cfg(all(
        feature = "declare-relay",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token"
    ))]
    #[test]
    fn rows_that_missed_a_declaration_hand_over_an_entity_on_every_key() {
        use crate::limit_binding::Quota;
        use crate::limits::SessionLimits;
        use crate::network_message::NetworkMessage;
        use crate::policy::DeclareQosExt;
        use std::string::ToString;
        use wz_session_core_test_support as fx;

        let mut limits = SessionLimits::defaults();
        if limits.select_max_remote_decls(Quota::at_most(1)).is_err() {
            // A build whose domain is one value states no lower quota.
            return;
        }
        let declared: std::vec::Vec<NetworkMessage> = [
            fx::declare_envelope_decl_subscriber(fx::decl_subscriber(1, 0, Some("lab/s1"))),
            fx::declare_envelope_decl_subscriber(fx::decl_subscriber(2, 0, Some("lab/s2"))),
            fx::declare_envelope_decl_queryable(fx::decl_queryable(3, 0, Some("lab/q"))),
        ]
        .into_iter()
        .map(|declare| NetworkMessage::Declare(std::boxed::Box::new(declare)))
        .collect();
        let handed = |limited: bool| {
            let mut first: PeerTables = PeerTables::default();
            if limited {
                first.limit_to(&limits);
            }
            hear(&mut first, &declared);
            let mut second: PeerTables = PeerTables::default();
            hear(&mut second, &first.hand_over(DeclareQosExt::Stamped));
            held_by(&second)
        };
        let queryables_of = |held: std::vec::Vec<(u64, std::string::String, bool)>| {
            held.into_iter()
                .map(|(id, key, _)| (id, key))
                .collect::<std::vec::Vec<_>>()
        };
        let (_, subscribers, queryables, _, _) = handed(false);
        assert_eq!(
            subscribers,
            [(1, "lab/s1".to_string()), (2, "lab/s2".to_string())],
            "CONTROL: rows of room enough hand over what they hold"
        );
        assert_eq!(
            queryables_of(queryables),
            [(3, "lab/q".to_string())],
            "CONTROL: and the queryable"
        );
        let (_, subscribers, queryables, _, _) = handed(true);
        assert_eq!(
            subscribers,
            [
                (1, "lab/s1".to_string()),
                (crate::declare::remote::SOURCED_ID_BASE, "**".to_string())
            ],
            "the subscriber missed is handed over as one on every key"
        );
        assert_eq!(
            queryables_of(queryables),
            [(3, "lab/q".to_string())],
            "a kind missed nothing of hands over no such entity"
        );
    }

    /// An entity the peer declared by its key (id `0`), which the tables hold under an id of their
    /// own, is handed over by its key, as the peer said it: the id the tables gave it is theirs and
    /// is not said. A token declared under an id of the peer's is handed over by that id. Turned red
    /// by a hand-over that says the id a row is held under (`wire_entity_id`).
    #[cfg(all(
        feature = "declare-relay",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token"
    ))]
    #[test]
    fn a_token_the_peer_declared_by_its_key_is_handed_over_by_its_key() {
        use crate::network_message::NetworkMessage;
        use crate::policy::DeclareQosExt;
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        let declared: std::vec::Vec<NetworkMessage> = [
            fx::declare_envelope_decl_token(fx::decl_token(0, 0, Some("lab/sourced"))),
            fx::declare_envelope_decl_token(fx::decl_token(3, 0, Some("lab/tok"))),
            fx::declare_envelope_decl_subscriber(fx::decl_subscriber(0, 0, Some("lab/s1"))),
            fx::declare_envelope_decl_subscriber(fx::decl_subscriber(0, 0, Some("lab/s2"))),
            fx::declare_envelope_decl_queryable(fx::decl_queryable(0, 0, Some("lab/q"))),
        ]
        .into_iter()
        .map(|declare| NetworkMessage::Declare(std::boxed::Box::new(declare)))
        .collect();
        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        let mut tables: PeerTables = PeerTables::default();
        hear(&mut tables, &declared);
        let held: std::vec::Vec<u64> = tables.tokens().iter().map(|(id, _)| id).collect();
        assert!(
            held.contains(&3) && held.iter().any(|id| *id > 3),
            "CONTROL: the token by its key is held under an id of the tables' own: {held:?}"
        );
        let mut said: std::vec::Vec<(u64, std::string::String)> = tables
            .hand_over(DeclareQosExt::Stamped)
            .iter()
            .filter_map(|message| match message {
                NetworkMessage::Declare(declare) => Some(declare),
                _ => None,
            })
            .filter_map(|declare| {
                let (id, wire) = match &declare.body {
                    DeclareOwnedVariant::CodecZenohDeclToken(decl) => (decl.id, &decl.keyexpr.body),
                    DeclareOwnedVariant::CodecZenohDeclSubscriber(decl) => {
                        (decl.id, &decl.keyexpr.body)
                    }
                    DeclareOwnedVariant::CodecZenohDeclQueryable(decl) => {
                        (decl.id, &decl.keyexpr.body)
                    }
                    _ => return None,
                };
                let key = crate::wireexpr_resolve::resolve_wireexpr_in(wire, (&none).into())?;
                Some((id, key))
            })
            .collect();
        said.sort();
        assert_eq!(
            said,
            std::vec![
                (0, std::string::String::from("lab/q")),
                (0, std::string::String::from("lab/s1")),
                (0, std::string::String::from("lab/s2")),
                (0, std::string::String::from("lab/sourced")),
                (3, std::string::String::from("lab/tok")),
            ],
            "each entity is said by the id the peer declared it under"
        );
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

    /// `each` rows of every table: the queries answered, each owing its `Final`.
    pub(super) fn rows(each: usize) -> PeerRows {
        PeerRows { finals: each }
    }

    /// A key arena of `bytes` bytes of blocks, lent from an arena of its own, so the arena the
    /// tables' rows are lent from is laid out by their plan alone.
    fn keys(bytes: usize) -> KeySpace {
        arena(KeySpace::span_bytes(bytes).expect("a small key arena"))
            .lend_keys(bytes, SessionLimits::defaults().max_keyexpr_bytes_held())
            .expect("the arena is the key arena's span")
    }

    /// Pools the faces share of `each` rows, none of them kept for any face, lent from an arena of their own, so the
    /// arena a peer's tables are lent from is laid out by their plan alone, and named by `keys`,
    /// the key arena the tables that keep rows in them are handed.
    fn pools(each: usize, keys: KeySpace) {
        let rows = PeerPoolRows {
            aliases: 0,
            shared_aliases: each,
            remote_decls: 0,
            shared_decls: each,
            interests: each,
            shared_interests: each,
        };
        lend_peer_pools(
            &mut arena(rows.arena_bytes().expect("small pools")),
            keys,
            rows,
            true,
        )
        .expect("the arena is the pools' span");
    }

    /// What lending the pools writes of their arena is its start, the directory and the pools' heads
    /// side by side: over marked memory, every byte past them keeps its mark, so on a host that
    /// gives memory a page at a time the rows no peer has written are no page. Turned red by a head
    /// that lies before its own pool's rows.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn lending_the_pools_writes_their_heads_side_by_side_alone() {
        const MARK: u8 = 0xA5;
        let rows = PeerPoolRows {
            aliases: 64,
            shared_aliases: 64,
            remote_decls: 64,
            shared_decls: 64,
            interests: 64,
            shared_interests: 64,
        };
        let bytes = rows.arena_bytes().expect("small pools");
        let memory: &'static mut [Block] =
            std::vec![Block([MARK; ARENA_ALIGN]); bytes / ARENA_ALIGN].leak();
        let base = NonNull::from(memory).cast::<u8>();
        // SAFETY: `bytes` bytes of blocks aligned to `ARENA_ALIGN`, leaked and used by nothing
        // else.
        let mut arena = unsafe { Arena::over(base, bytes) };
        lend_peer_pools(&mut arena, keys(1024), rows, false).expect("the arena is the pools' span");
        assert_eq!(arena.high_water(), bytes, "every byte is lent");
        let written = rows.directory_bytes().expect("a small directory");
        // SAFETY: the bytes lie in the memory above and nothing writes them meanwhile.
        let marked = |at: usize| unsafe { base.as_ptr().add(at).read() == MARK };
        assert!((0..written).any(|at| !marked(at)), "CONTROL: a lend writes");
        assert!(
            (written..bytes).all(marked),
            "nothing past the heads is written"
        );
    }

    /// Pools laid at their offsets of an arena a plan laid out are those a lend of their own span
    /// makes, each in a run of its own or those a declaration takes a row of beside one another:
    /// each place of the directory the rows of its own count, named by the key arena, and the lay
    /// writes the directory's span alone, apart from the rows. Turned red by a lay that lends another
    /// count, leaves the directory unnamed, writes among the rows, or counts fewer slots of those
    /// than the largest has.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn pools_laid_at_their_offset_are_lent_their_counts() {
        let rows = PeerPoolRows {
            aliases: 2,
            shared_aliases: 1,
            remote_decls: 5,
            shared_decls: 2,
            interests: 7,
            shared_interests: 3,
        };
        let heads = rows.directory_bytes().expect("a small directory");
        let apart = rows.row_bytes().expect("small pools");
        assert_eq!(rows.arena_bytes(), Some(heads + apart));
        assert_eq!(rows.laid_bytes(false), Some(apart));
        for beside in [false, true] {
            let bytes = rows.laid_bytes(beside).expect("small pools");
            // The rows, a span's gap, then the directory's span.
            let directory = At::START.past(bytes + ARENA_ALIGN);
            let blocks = (bytes + ARENA_ALIGN + heads) / ARENA_ALIGN;
            let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
            // SAFETY: the region is aligned to `ARENA_ALIGN`, zero, leaked and used by nothing else.
            let arena = unsafe {
                Arena::over_zeroed(NonNull::from(region).cast::<u8>(), blocks * ARENA_ALIGN)
            };
            // SAFETY: the pools' two spans lie inside the arena, apart, and are laid once.
            let laid = unsafe { Laid::over(&arena, blocks * ARENA_ALIGN) };
            let space = keys(1024);
            lay_peer_pools(
                &laid,
                directory,
                (At::START, bytes),
                space,
                rows,
                beside,
                false,
            );
            let from = laid.span(At::START, bytes + ARENA_ALIGN);
            // SAFETY: the bytes lie in the arena, zero as it was taken, and nothing writes them here.
            let unwritten =
                unsafe { core::slice::from_raw_parts(from.as_ptr(), bytes + ARENA_ALIGN) };
            assert!(unwritten.iter().all(|byte| *byte == 0), "no row is written");
            let counts = peer_pool_counts(space).expect("the pools were laid");
            assert_eq!(
                (counts.aliases.rows, counts.declarations.rows),
                (3, 17),
                "each place its own count"
            );
            #[cfg(feature = "alloc")]
            assert_eq!(counts.repeats.rows, 12, "the repeats' own count");
        }
    }

    /// The slots of the pools beside one another lie down from the end of the pools' bytes, none
    /// over another's and none under the rows of the pool that lies apart. Turned red by a pool that
    /// starts at its neighbour's slot, by a stride that leaves one of them out, or by bytes that count
    /// the smaller of their rooms.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn the_two_pools_slots_lie_down_from_the_end_of_their_bytes() {
        let sizes = [(3_usize, 5_usize), (9, 2)];
        for (aliases, remote_decls) in sizes {
            let rows = PeerPoolRows {
                aliases,
                shared_aliases: 2,
                remote_decls,
                shared_decls: 1,
                interests: 7,
                shared_interests: 3,
            };
            let under = rows.beside_bytes().expect("small pools");
            assert_eq!(
                under,
                Arena::span((aliases + 2).max(3 * remote_decls + 1) * BESIDE_STEP).unwrap()
            );
            assert_eq!(
                rows.laid_bytes(true),
                Some(rows.apart_bytes().unwrap() + under)
            );
            let mut slots = std::vec![];
            let mut first = under - BESIDE_STEP;
            for place in (0..PeerSlot::COUNT).filter(|place| lies_beside(*place)) {
                let Some(shape) = peer_shape(place) else {
                    // A build without `alloc` keeps no repeats.
                    continue;
                };
                for at in 0..rows.rows_at()[place] {
                    slots.push((first - at * BESIDE_STEP, shape.slot()));
                }
                first += beside_slot(&shape);
            }
            assert_eq!(first, under, "a slot of each fills a stride");
            slots.sort_unstable();
            for pair in slots.windows(2) {
                assert!(pair[0].0 + pair[0].1 <= pair[1].0, "no slot over another");
            }
        }
    }

    /// Two peers and the kinds of each keep what they declare in one pool, sixteen rows of it kept
    /// for each table and the rest shared, so few here that one peer may take them all: it is
    /// refused its next, and the other still declares what it was kept. A row withdrawn from past the
    /// kept ones is one of the rest again, and one from among them is not. Turned red by a table that
    /// takes another's rows, by a row of the rest counted once and not given back, or by a kind lent
    /// a pool of its own.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber",
        feature = "peer-row-pools"
    ))]
    #[test]
    fn a_peer_that_declares_many_leaves_the_others_what_they_were_kept() {
        use crate::row_pool::OWN_ROWS;
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        const REST: usize = 4;
        if caps::MAX_REMOTE_DECLS <= OWN_ROWS + REST {
            // A table's own bound refuses before the pool has none left.
            return;
        }
        let keys = keys(8192);
        let rows = PeerPoolRows {
            aliases: 1,
            shared_aliases: 0,
            remote_decls: 2 * OWN_ROWS,
            shared_decls: REST,
            interests: 1,
            shared_interests: 0,
        };
        lend_peer_pools(
            &mut arena(rows.arena_bytes().expect("small pools")),
            keys,
            rows,
            false,
        )
        .expect("the arena is the pools' span");
        let mut faces = faces_sharing(2, keys);
        let mut table = RemoteSubscribers::default();
        let held = |tables: &PeerTables<Lent>| {
            (
                tables.remote_subscribers().declared_count(),
                tables.remote_subscribers().refusals(),
            )
        };
        for id in 1..=(OWN_ROWS + REST) as u64 + 1 {
            declare_subscriber(&mut table, &mut faces[0], id, &std::format!("demo/a/{id}"));
        }
        assert_eq!(
            held(&faces[0]),
            (OWN_ROWS + REST, 1),
            "its own and the rest"
        );
        for id in 1..=OWN_ROWS as u64 + 1 {
            declare_subscriber(&mut table, &mut faces[1], id, &std::format!("demo/b/{id}"));
        }
        assert_eq!(held(&faces[1]), (OWN_ROWS, 1), "its own");
        let counts = peer_pool_counts(keys).expect("shared pools").declarations;
        assert_eq!(
            (counts.rows, counts.used, counts.refused),
            (6 * OWN_ROWS + REST, 2 * OWN_ROWS + REST, 2),
            "one pool of the three kinds, the kept rows of the other kinds untaken"
        );
        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        let withdraw = |tables: &mut PeerTables<Lent>, id| {
            RemoteSubscribers::default().dispatch_declare(
                tables.remote_subscribers_mut(),
                &DeclareOwnedVariant::CodecZenohUndeclSubscriber(fx::undecl_subscriber(id)),
                &none,
            );
        };
        withdraw(&mut faces[1], 3);
        declare_subscriber(&mut table, &mut faces[0], 90, "demo/a/90");
        assert_eq!(
            held(&faces[0]),
            (OWN_ROWS + REST, 2),
            "a row the other peer was kept is none of the rest"
        );
        withdraw(&mut faces[0], 5);
        declare_subscriber(&mut table, &mut faces[1], 91, "demo/b/91");
        declare_subscriber(&mut table, &mut faces[1], 92, "demo/b/92");
        assert_eq!(
            held(&faces[1]),
            (OWN_ROWS + 1, 1),
            "its own, and one given back"
        );
        faces[0].forget_peer();
        for id in 93..93 + REST as u64 {
            declare_subscriber(&mut table, &mut faces[1], id, &std::format!("demo/b/{id}"));
        }
        assert_eq!(
            held(&faces[1]),
            (OWN_ROWS + REST, 2),
            "a peer that went gives back all it held of the rest"
        );
    }

    /// A peer that declares all it can of a kind leaves some of the rows the peers share, so another
    /// that comes after it declares past what it was kept. The CONTROL is a session of one peer, which
    /// leaves them to no one and is lent every one. Turned red by a pool that hands its shared rows to
    /// whichever peer asks first (`SlotSpace::share`), or by one peer's pool held back.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber",
        feature = "peer-row-pools"
    ))]
    #[test]
    fn a_peer_that_declares_all_it_can_leaves_shared_rows_to_the_next() {
        use crate::row_pool::OWN_ROWS;

        const SHARED: usize = 90;
        // Eight ninths of the shared rows, eight times the ten left.
        const MOST: usize = 80;
        if caps::MAX_REMOTE_DECLS <= OWN_ROWS + SHARED {
            // A table's own bound refuses before the pool does.
            return;
        }
        // What each of `peers` peers holds once each, one after the other, declared until refused.
        let hold = |peers: usize| -> std::vec::Vec<usize> {
            let keys = keys(65_536);
            let rows = PeerPoolRows {
                aliases: 1,
                shared_aliases: 0,
                remote_decls: peers * OWN_ROWS,
                shared_decls: SHARED,
                interests: 1,
                shared_interests: 0,
            };
            lend_peer_pools(
                &mut arena(rows.arena_bytes().expect("small pools")),
                keys,
                rows,
                peers == 1,
            )
            .expect("the arena is the pools' span");
            let mut faces = faces_sharing(peers, keys);
            let mut table = RemoteSubscribers::default();
            for (peer, face) in faces.iter_mut().enumerate() {
                for id in 1.. {
                    declare_subscriber(&mut table, face, id, &std::format!("demo/{peer}/{id}"));
                    if face.remote_subscribers().refusals() != 0 {
                        break;
                    }
                }
            }
            (faces.iter())
                .map(|face| face.remote_subscribers().declared_count())
                .collect()
        };
        assert_eq!(hold(1), [OWN_ROWS + SHARED], "CONTROL: one peer alone");
        let held = hold(2);
        assert_eq!(held[0], OWN_ROWS + MOST);
        assert!(held[1] > OWN_ROWS, "{held:?}");
    }

    /// A member of a group that declares all it can of a kind, alone there, leaves some of the rows
    /// the peers share, so another that declares after it is kept what it says, in the group's one table.
    /// Turned red by a table whose members are lent rows as one peer (`RawRows::past_of_one`): the
    /// second is refused its first.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber",
        feature = "peer-row-pools",
        feature = "session-multicast"
    ))]
    #[test]
    fn a_member_that_declares_all_it_can_leaves_shared_rows_to_the_next() {
        use crate::row_pool::OWN_ROWS;
        use crate::wire_id::sender_entity_id;

        const SHARED: usize = 90;
        if caps::MAX_REMOTE_DECLS <= OWN_ROWS + SHARED {
            // A table's own bound refuses before the pool does.
            return;
        }
        let keys = keys(65_536);
        let rows = PeerPoolRows {
            aliases: 1,
            shared_aliases: 0,
            remote_decls: OWN_ROWS,
            shared_decls: SHARED,
            interests: 1,
            shared_interests: 0,
        };
        lend_peer_pools(
            &mut arena(rows.arena_bytes().expect("small pools")),
            keys,
            rows,
            false,
        )
        .expect("the arena is the pools' span");
        let mut faces = faces_sharing(1, keys);
        let group = &mut faces[0];
        let mut table = RemoteSubscribers::default();
        let mut declare_all = |member: u64| {
            let held = group.remote_subscribers().declared_count();
            let refused = group.remote_subscribers().refusals();
            for id in 1.. {
                let id = sender_entity_id(member, id);
                declare_subscriber(&mut table, group, id, &std::format!("demo/{id}"));
                if group.remote_subscribers().refusals() != refused {
                    break;
                }
            }
            group.remote_subscribers().declared_count() - held
        };
        assert_eq!(
            [1, 2].map(&mut declare_all),
            [OWN_ROWS + 80, 10],
            "eight times the ten left, and those"
        );
    }

    /// Each place of the directory is lent the rows of its own count, a place the build keeps no
    /// kind of none, and an arena a span short of the plan refuses the lend. Turned red by a place
    /// read with another place's count, or by a shape the build keeps left out of the plan.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn each_place_is_lent_its_own_count() {
        let rows = PeerPoolRows {
            aliases: 2,
            shared_aliases: 1,
            remote_decls: 5,
            shared_decls: 2,
            interests: 7,
            shared_interests: 3,
        };
        let bytes = rows.arena_bytes().expect("small pools");
        let space = keys(1024);
        lend_peer_pools(&mut arena(bytes), space, rows, false)
            .expect("the arena is the pools' span");
        let counts = peer_pool_counts(space).expect("the pools were lent");
        let repeats = if cfg!(feature = "alloc") { 12 } else { 0 };
        let interests = if cfg!(all(
            feature = "declare-subscriber",
            feature = "interest-future"
        )) {
            10
        } else {
            0
        };
        assert_eq!(
            [
                counts.aliases.rows,
                counts.declarations.rows,
                counts.repeats.rows,
                counts.interests.rows,
            ],
            [3, 17, repeats, interests]
        );
        assert_eq!(
            PEER_POOLS,
            2 + usize::from(repeats > 0) + usize::from(interests > 0),
            "every pool has a head"
        );
        assert!(
            lend_peer_pools(&mut arena(bytes - ARENA_ALIGN), keys(1024), rows, false).is_err(),
            "an arena a span short of the plan is refused"
        );
    }

    /// What the alias table `table` of the lent policy binds to `id`, read in one call
    /// (`PeerIds::find_lent`) and through the table it lends (`PeerIds::lend_ref`).
    #[cfg(feature = "peer-row-pools")]
    fn found_both_ways(
        table: &crate::id_map::PeerAliases<Lent>,
        keys: &crate::key_arena::LentKeys,
        id: u64,
    ) -> (Option<std::string::String>, Option<std::string::String>) {
        use crate::id_map::{IdRead, PeerIds};
        // SAFETY: each caller passes the keys that name the space the table's rows lie in for the
        // aliases' slot, or a table that holds no row.
        unsafe {
            (
                PeerIds::find_lent(table, keys, PeerSlot::Aliases, id)
                    .map(|row| row.key().as_str().into()),
                PeerIds::lend_ref(table, keys, PeerSlot::Aliases)
                    .find(id)
                    .map(|row| row.key().as_str().into()),
            )
        }
    }

    /// A peer's alias table whose rows lie in the session's pools finds an id in one call as the
    /// table it lends finds it: a bound id its key, an id never bound and one unbound nothing, and
    /// a table that holds no row nothing whatever its keys name. Turned red by a one-call find
    /// that reads another slot's space, finds the wrong row, or finds an id after its unbinding.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn a_lent_table_finds_in_one_call_what_the_table_it_lends_finds() {
        use crate::id_map::{key_text_as, IdMap, PeerAliases, PeerIds};

        let space = keys(256);
        pools(4, space);
        let keys = crate::key_arena::LentKeys::from(space);
        let mut table = PeerAliases::<Lent>::default();
        {
            // SAFETY: the table's rows lie in the space the keys name for the aliases' slot.
            let mut lent = unsafe { PeerIds::lend(&mut table, &keys, PeerSlot::Aliases) };
            for (id, text) in [(3, "demo/three"), (5, "demo/five")] {
                let key = key_text_as::<Lent>(&keys, text).expect("room for the key");
                assert!(
                    lent.bind(id, crate::id_map::AliasRow::new(key)).is_ok(),
                    "room for the row"
                );
            }
        }
        let text = |s: &str| Some(std::string::String::from(s));
        assert_eq!(
            found_both_ways(&table, &keys, 3),
            (text("demo/three"), text("demo/three"))
        );
        assert_eq!(
            found_both_ways(&table, &keys, 5),
            (text("demo/five"), text("demo/five"))
        );
        assert_eq!(
            found_both_ways(&table, &keys, 4),
            (None, None),
            "never bound"
        );
        {
            // SAFETY: as above.
            let mut lent = unsafe { PeerIds::lend(&mut table, &keys, PeerSlot::Aliases) };
            assert!(lent.unbind(3).is_some(), "CONTROL: the id was bound");
        }
        assert_eq!(found_both_ways(&table, &keys, 3), (None, None), "unbound");
        assert_eq!(
            found_both_ways(&table, &keys, 5),
            (text("demo/five"), text("demo/five")),
            "the other row kept"
        );
        let empty = PeerAliases::<Lent>::default();
        assert_eq!(
            found_both_ways(&empty, &crate::key_arena::LentKeys::default(), 5),
            (None, None),
            "a table of no row, lent no space"
        );
        // SAFETY: as above.
        unsafe { PeerIds::release(&mut table, &keys, PeerSlot::Aliases) };
        assert_eq!(space.counts().used, 0, "every key given back");
    }

    /// A peer's alias table whose rows lie in the session's pools binds, unbinds, counts a refusal
    /// and forgets every id in one call each: a held id is rebound in its own row whatever the
    /// quota, a NEW id past the quota or past the pool's rows is refused and counted, an unbind
    /// hands back the id's own value and gives its row back to the pool, and a reset gives back
    /// every row and keeps the count. Turned red by a one-call bind that takes a second row for a
    /// held id, an unbind that hands back another id's value or keeps its row, or a refusal left
    /// uncounted.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn a_lent_table_binds_and_unbinds_in_one_call() {
        use crate::id_map::{key_text_as, AliasRow, IdRead, PeerAliases, PeerIds};

        let space = keys(1024);
        pools(4, space);
        let keys = crate::key_arena::LentKeys::from(space);
        let slot = PeerSlot::Aliases;
        let row = |text: &str| AliasRow::new(key_text_as::<Lent>(&keys, text).expect("room"));
        let text_of = |row: Option<crate::id_map::PeerAliasRow<Lent>>| {
            row.map(|row| std::string::String::from(row.key().as_str()))
        };
        let mut table = PeerAliases::<Lent>::default();
        let within_two = |count: usize| count <= 2;
        // SAFETY: here and below, the table's rows lie in the space the keys name for the
        // aliases' slot.
        assert!(unsafe {
            PeerIds::bind_lent(&mut table, &keys, slot, 3, row("demo/3"), within_two)
        }
        .is_ok_and(|held| held.is_none()));
        // SAFETY: as above.
        assert!(unsafe {
            PeerIds::bind_lent(&mut table, &keys, slot, 5, row("demo/5"), within_two)
        }
        .is_ok());
        // SAFETY: as above.
        let past =
            unsafe { PeerIds::bind_lent(&mut table, &keys, slot, 7, row("demo/7"), within_two) };
        assert!(past.is_err(), "a NEW id past the quota");
        drop(past);
        // SAFETY: as above.
        let held =
            unsafe { PeerIds::bind_lent(&mut table, &keys, slot, 3, row("demo/3b"), within_two) };
        assert_eq!(
            text_of(held.ok().flatten()),
            Some("demo/3".into()),
            "a held id is rebound whatever the quota"
        );
        // SAFETY: as above.
        unsafe { PeerIds::count_refused_lent(&mut table, &keys, slot) };
        // SAFETY: as above.
        let read = unsafe { PeerIds::lend_ref(&table, &keys, slot) };
        assert_eq!((read.count(), read.refusals()), (2, 2), "(held, refused)");
        // SAFETY: as above.
        let five = unsafe { PeerIds::unbind_lent(&mut table, &keys, slot, 5) };
        assert_eq!(text_of(five), Some("demo/5".into()), "the id's own value");
        // SAFETY: as above.
        assert!(unsafe { PeerIds::unbind_lent(&mut table, &keys, slot, 5) }.is_none());
        // SAFETY: as above.
        assert!(unsafe { PeerIds::unbind_lent(&mut table, &keys, slot, 4) }.is_none());
        // SAFETY: as above.
        let three = unsafe { PeerIds::find_lent(&table, &keys, slot, 3) };
        assert_eq!(
            three.map(|row| row.key().as_str()),
            Some("demo/3b"),
            "the other row kept"
        );
        // Three NEW ids fill the pool's four rows only if the unbind gave its row back.
        let any = |_: usize| true;
        for id in [10, 11, 12] {
            // SAFETY: as above.
            let bound =
                unsafe { PeerIds::bind_lent(&mut table, &keys, slot, id, row("demo/n"), any) };
            assert!(bound.is_ok(), "id {id}: a row of the pool");
        }
        // SAFETY: as above.
        let full = unsafe { PeerIds::bind_lent(&mut table, &keys, slot, 13, row("demo/n"), any) };
        assert!(full.is_err(), "the pool has no row left");
        drop(full);
        // SAFETY: as above.
        unsafe { PeerIds::reset_lent(&mut table, &keys, slot) };
        // SAFETY: as above.
        let read = unsafe { PeerIds::lend_ref(&table, &keys, slot) };
        assert_eq!((read.count(), read.refusals()), (0, 3), "(held, refused)");
        assert_eq!(space.counts().used, 0, "every key given back");
    }

    /// A lent table answers the row its bind wrote, so no caller finds it again: a new id's row
    /// and not held, a held id's row with its new value and held, and, where the bind is asked to
    /// keep a held id, the row with its value as it was. Turned red by a bind that answers a row
    /// other than the one its walk reached, or one asked to keep that replaces.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn a_lent_table_answers_the_row_it_binds_and_keeps_a_held_one_where_asked() {
        use crate::id_map::{key_text_as, AliasRow, IdRead, PeerAliases, PeerIds};

        let space = keys(1024);
        pools(4, space);
        let keys = crate::key_arena::LentKeys::from(space);
        let slot = PeerSlot::Aliases;
        let row = |text: &str| AliasRow::new(key_text_as::<Lent>(&keys, text).expect("room"));
        let mut table = PeerAliases::<Lent>::default();
        let mut bind = |text: &str, keep: bool| {
            // SAFETY: the table's rows lie in the space the keys name for the aliases' slot.
            let bound = unsafe {
                PeerIds::bind_lent_row(&mut table, &keys, slot, 3, row(text), keep, |_| true)
            }
            .expect("a row of the pool");
            let text = bound
                .row
                .map(|row| std::string::String::from(row.key().as_str()));
            (text, bound.held)
        };
        assert_eq!(bind("demo/3", false), (Some("demo/3".into()), false));
        assert_eq!(bind("demo/3b", false), (Some("demo/3b".into()), true));
        assert_eq!(bind("demo/3c", true), (Some("demo/3b".into()), true));
        // SAFETY: as above.
        let read = unsafe { PeerIds::lend_ref(&table, &keys, slot) };
        assert_eq!(read.count(), 1, "one id, one row");
        // SAFETY: as above.
        unsafe { PeerIds::reset_lent(&mut table, &keys, slot) };
        assert_eq!(space.counts().used, 0, "every key given back");
    }

    /// A peer's alias table whose rows lie in the session's pools is walked in one call and counted
    /// with no space read: the walk hands out every bound id with its own value, in the order they
    /// were bound, as the table it lends does; the counts are the same whatever the keys name; and a
    /// table of no row walks over nothing. Turned red by a one-call walk that starts in another
    /// slot's space or past the first row, or a count that is not the table's own.
    #[cfg(feature = "peer-row-pools")]
    #[test]
    fn a_lent_table_is_walked_in_one_call_and_counted_without_its_space() {
        use crate::id_map::{key_text_as, AliasRow, IdRead, PairedIds, PeerAliases, PeerIds};
        use std::string::String;
        use std::vec::Vec;

        let space = keys(1024);
        pools(4, space);
        let keys = crate::key_arena::LentKeys::from(space);
        let no_keys = crate::key_arena::LentKeys::default();
        let slot = PeerSlot::Aliases;
        let mut table = PeerAliases::<Lent>::default();
        let walked = |table: &PeerAliases<Lent>, keys: &crate::key_arena::LentKeys| -> Vec<_> {
            // SAFETY: here and below, the table's rows lie in the space the keys name for the
            // aliases' slot, or the keys name none.
            unsafe { PeerIds::entries_lent(table, keys, slot) }
                .map(|(id, row)| (id, String::from(row.key().as_str())))
                .collect()
        };
        assert_eq!(walked(&table, &keys), [], "no row");
        for (id, text) in [(9, "demo/9"), (3, "demo/3"), (5, "demo/5")] {
            let row = AliasRow::new(key_text_as::<Lent>(&keys, text).expect("room"));
            // SAFETY: as above.
            let bound = unsafe { PeerIds::bind_lent(&mut table, &keys, slot, id, row, |_| true) };
            assert!(bound.is_ok(), "id {id}: a row of the pool");
        }
        // SAFETY: as above.
        unsafe { PeerIds::count_refused_lent(&mut table, &keys, slot) };
        let all = [
            (9, String::from("demo/9")),
            (3, String::from("demo/3")),
            (5, String::from("demo/5")),
        ];
        assert_eq!(walked(&table, &keys), all, "in the order they were bound");
        // SAFETY: as above.
        let lent = unsafe { PeerIds::lend_ref(&table, &keys, slot) };
        let by_the_lend: Vec<_> = lent
            .into_entries()
            .map(|(id, row)| (id, String::from(row.key().as_str())))
            .collect();
        assert_eq!(by_the_lend, all, "CONTROL: what the lent table hands out");
        assert_eq!(walked(&table, &no_keys), [], "keys that name no space");
        for keys in [&keys, &no_keys] {
            // SAFETY: as above; a count reads no space.
            let paired = unsafe { PairedIds::new(&table, keys, slot) };
            assert_eq!((paired.count(), paired.refusals()), (3, 1));
        }
        // SAFETY: as above.
        unsafe { PeerIds::release(&mut table, &keys, slot) };
        assert_eq!(walked(&table, &keys), [], "released");
        assert_eq!(space.counts().used, 0, "every key given back");
    }

    /// The repeats of a peer whose rows lie in the session's pools are recorded and forgotten in
    /// one call each: a repeat recorded again is rebound in its row, a forgotten one hands back the
    /// id it stood for and its row, and one never recorded stands for nothing. Turned red by a
    /// record that the read does not find, or a forget or a clear that keeps a row the pool lends
    /// again.
    #[cfg(all(feature = "alloc", feature = "peer-row-pools"))]
    #[test]
    fn lent_repeats_are_recorded_and_forgotten_in_one_call() {
        use crate::id_map::DeclaredAliases;

        let space = keys(256);
        pools(2, space);
        let keys = crate::key_arena::LentKeys::from(space);
        let slot = PeerSlot::Repeats;
        let mut aliases = DeclaredAliases::<Lent>::default();
        // SAFETY: here and below, the repeats' rows lie in the space the keys name for the
        // repeats' slot.
        unsafe {
            aliases.insert_lent(&keys, slot, 3, 1);
            aliases.insert_lent(&keys, slot, 3, 2);
            aliases.insert_lent(&keys, slot, 4, 1);
        }
        // SAFETY: as above.
        let told =
            |aliases: &DeclaredAliases<Lent>, id| unsafe { aliases.told_lent(&keys, slot, id) };
        assert_eq!((told(&aliases, 3), told(&aliases, 4)), (Some(2), Some(1)));
        // SAFETY: as above.
        assert_eq!(unsafe { aliases.remove_lent(&keys, slot, 3) }, Some(2));
        // SAFETY: as above.
        assert_eq!(
            unsafe { aliases.remove_lent(&keys, slot, 5) },
            None,
            "never recorded"
        );
        assert_eq!(told(&aliases, 3), None, "forgotten");
        // A third repeat finds a row of the pool's two only if the forget gave its row back.
        // SAFETY: as above.
        unsafe { aliases.insert_lent(&keys, slot, 6, 1) };
        assert_eq!((told(&aliases, 6), told(&aliases, 4)), (Some(1), Some(1)));
        // A pool lent at the open has its memory, with a row free or without one.
        // SAFETY: as above.
        assert!(unsafe { aliases.take_rows_lent(&keys, slot) });
        // SAFETY: as above.
        unsafe { aliases.clear_lent(&keys, slot) };
        assert_eq!((told(&aliases, 6), told(&aliases, 4)), (None, None));
        // Two repeats find the pool's two rows only if the clear gave both back.
        // SAFETY: as above.
        unsafe {
            aliases.insert_lent(&keys, slot, 7, 1);
            aliases.insert_lent(&keys, slot, 8, 1);
        }
        assert_eq!((told(&aliases, 7), told(&aliases, 8)), (Some(1), Some(1)));
        // SAFETY: as above.
        unsafe { aliases.release(&keys, slot) };
    }

    /// A peer whose rows lie in the session's pools has an entity it declares under three ids told
    /// once, with the key its row keeps, and told gone once, under the id it was told by, as the
    /// last of the three goes, whichever of them goes first; one declared and retracted with no
    /// other beside it is told both, and an undeclaration of an id never declared neither. Turned
    /// red by an undeclaration that does not read the rows left, by one that reads the row that
    /// goes as one left, or by a table of no row read as one that names the entity.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber",
        feature = "declaration-repeats-once",
        feature = "peer-row-pools"
    ))]
    #[test]
    fn a_lent_peers_repeats_are_told_once_and_told_gone_once() {
        use crate::decl_sink::{BoxedDeclSink, BoxedUndeclSink, DeclView};
        use crate::declare::remote::{DeclKind, RemoteDeclPeer, RemoteDeclTable};
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use std::sync::{Arc, Mutex};
        use wz_session_core_test_support::{decl_subscriber, undecl_subscriber};

        let space = keys(1024);
        pools(4, space);
        let keys = LentKeys::from(space);
        let told: Arc<Mutex<std::vec::Vec<(char, u64)>>> = Arc::default();
        let (declared, gone) = (Arc::clone(&told), Arc::clone(&told));
        let mut table = RemoteDeclTable::<BoxedDeclSink, BoxedUndeclSink>::default();
        let mut peer = RemoteDeclPeer::<Lent>::default();
        let sub = DeclKind::Subscriber;
        let mut said = |table: &mut RemoteDeclTable<BoxedDeclSink, BoxedUndeclSink>, declare| {
            let none = hashbrown::HashMap::new();
            table.dispatch_declare_with_local(
                sub,
                &mut peer,
                &keys,
                &declare,
                &none,
                crate::declare::remote::LocalMatch::new(&|_| false),
            );
            peer.declared_count(&keys, sub)
        };
        let declare = |id| {
            DeclareOwnedVariant::CodecZenohDeclSubscriber(decl_subscriber(id, 0, Some("demo/a")))
        };
        let undeclare = |id| DeclareOwnedVariant::CodecZenohUndeclSubscriber(undecl_subscriber(id));
        assert_eq!(said(&mut table, declare(9)), 1, "with no observer, held");
        assert_eq!(said(&mut table, undeclare(9)), 0);
        table
            .on_declared_sink(BoxedDeclSink::new(move |decl: &dyn DeclView| {
                assert!(
                    decl.keyexpr_held()
                        .is_some_and(|held| held.as_str() == "demo/a"),
                    "the key as the row keeps it"
                );
                declared.lock().unwrap().push(('+', decl.id()));
            }))
            .expect("room for one observer");
        table
            .on_undeclared_sink(BoxedUndeclSink::new(move |id| {
                gone.lock().unwrap().push(('-', id));
            }))
            .expect("room for one observer");
        for (id, held) in [(1, 1), (2, 2), (3, 3)] {
            assert_eq!(said(&mut table, declare(id)), held, "each id has its row");
        }
        assert_eq!(*told.lock().unwrap(), [('+', 1)], "one entity");
        for (id, held) in [(1, 2), (5, 2), (3, 1)] {
            assert_eq!(said(&mut table, undeclare(id)), held);
        }
        assert_eq!(*told.lock().unwrap(), [('+', 1)], "id 2 still names it");
        assert_eq!(said(&mut table, undeclare(2)), 0);
        assert_eq!(*told.lock().unwrap(), [('+', 1), ('-', 1)]);
        assert_eq!(said(&mut table, declare(4)), 1);
        assert_eq!(said(&mut table, undeclare(4)), 0);
        assert_eq!(told.lock().unwrap()[2..], [('+', 4), ('-', 4)]);
        assert_eq!(space.counts().used, 0, "every key given back");
    }

    /// The rows a key's list names are those a walk of every row finds on it, whatever the peers of two
    /// faces declared, took back, numbered anew or lost before, in every order of so many of those, and a
    /// token says alone that it is on its key as one row is. Turned red by a row that does not join its
    /// key's list, leaves it late or takes another along, or is named by another face or id.
    #[cfg(all(feature = "codec-declare", feature = "declare-token", wz_token_lists))]
    #[test]
    fn a_keys_list_names_the_rows_a_walk_of_them_all_finds_on_it() {
        use crate::declare::liveliness_subscriber::TokenNews;
        use crate::declare::remote::DeclKind;
        use crate::slot_map::finds;
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use std::collections::BTreeMap;
        use wz_session_core_test_support::{decl_token, undecl_token};

        #[derive(Clone, Copy, Debug)]
        enum Step {
            Declare(u64, usize),
            TakeBack(u64),
            Rename(u64, u64),
            Lose,
        }
        const KEYS: [&str; 2] = ["demo/a", "demo/b"];
        const FACES: [usize; 2] = [0, 7];
        const DEEP: u32 = 4;
        let mut steps = std::vec::Vec::new();
        for id in [1, 2] {
            for key in 0..KEYS.len() {
                steps.push(Step::Declare(id, key));
            }
            steps.push(Step::TakeBack(id));
        }
        steps.extend([Step::Rename(1, 3), Step::Lose]);

        let space = keys(1024);
        pools(16, space);
        let keys = LentKeys::from(space);
        let mut faces = FACES.map(|place| {
            let limits = SessionLimits::defaults();
            let mut face = PeerTables::<Lent>::lent(&mut arena(1 << 16), space, rows(1), &limits)
                .expect("the arena has the rows");
            face.set_place(place);
            face
        });
        let mut held: [BTreeMap<u64, usize>; 2] = Default::default();
        let take = |face: &mut PeerTables<Lent>, body: &DeclareOwnedVariant| {
            let PeerTablesMut {
                subscribers,
                remote,
                ..
            } = face.views_mut();
            let spaces = subscribers.into_shared().mapping_spaces();
            let mut news = TokenNews::default();
            remote
                .into_tokens()
                .take_token(body, spaces, false, &mut news);
        };
        let run = |faces: &mut [PeerTables<Lent>; 2],
                   held: &mut [BTreeMap<u64, usize>; 2],
                   at: usize,
                   step: Step| {
            let (face, held) = (&mut faces[at], &mut held[at]);
            match step {
                Step::Declare(id, key) => {
                    let token = decl_token(id, 0, Some(KEYS[key]));
                    take(face, &DeclareOwnedVariant::CodecZenohDeclToken(token));
                    held.entry(id).or_insert(key);
                }
                Step::TakeBack(id) => {
                    take(
                        face,
                        &DeclareOwnedVariant::CodecZenohUndeclToken(undecl_token(id)),
                    );
                    held.remove(&id);
                }
                Step::Rename(id, now) => {
                    if held.contains_key(&id) && !held.contains_key(&now) {
                        face.remote_mut().rename(DeclKind::Token, id, now);
                        let key = held.remove(&id).expect("it is held");
                        held.insert(now, key);
                    }
                }
                Step::Lose => {
                    let mut news = TokenNews::default();
                    while face.tokens_mut().take_lost(&mut news) {}
                    held.clear();
                }
            }
        };
        let turns = steps.len() * FACES.len();
        for order in 0..turns.pow(DEEP) {
            let mut left = order;
            for _ in 0..DEEP {
                let (step, at) = (steps[left % turns / 2], left % 2);
                left /= turns;
                run(&mut faces, &mut held, at, step);
                for (key, text) in KEYS.iter().enumerate() {
                    let mut walked: std::vec::Vec<(usize, u64)> = std::vec::Vec::new();
                    for (place, held) in FACES.iter().zip(&held) {
                        let on_key = held.iter().filter(|(_, on)| **on == key);
                        walked.extend(on_key.map(|(id, _)| (*place, *id)));
                    }
                    let listed = |rows: TokenRows| -> std::vec::Vec<(usize, u64)> {
                        let mut listed: std::vec::Vec<(usize, u64)> = rows
                            .map(|row| match row {
                                TokenRow::Peer {
                                    face,
                                    id,
                                    gone: false,
                                } => (face, id),
                                other => panic!("order {order}: {other:?}"),
                            })
                            .collect();
                        listed.sort_unstable();
                        listed
                    };
                    // SAFETY: no row changes while the list is read.
                    let found = listed(unsafe { tokens_on(&keys, text) });
                    assert_eq!(found, walked, "order {order}, after {step:?} on {text}");
                    for (face, held) in faces.iter().zip(&held) {
                        for (id, _) in held.iter().filter(|(_, on)| **on == key) {
                            assert_eq!(said_alone(face, *id), walked.len() == 1);
                            // SAFETY: as above.
                            let beside = finds::of_texts(|| {
                                listed(unsafe { known(face, *id).rows_on_key(&keys) })
                            });
                            assert_eq!(beside, (0, walked.clone()), "read from its row alone");
                            let tokens = face.tokens();
                            let held = tokens.known_token(*id, text).map(|token| token.id);
                            assert_eq!(held, Some(*id));
                            assert!(tokens.known_token(*id, "demo/other").is_none());
                        }
                    }
                }
            }
            for at in 0..FACES.len() {
                run(&mut faces, &mut held, at, Step::Lose);
            }
            assert_eq!(
                space.counts().used,
                0,
                "order {order}: every key given back"
            );
        }
    }

    /// Whether the token `face` holds under `id`, not 0, is alone on its key, as a walk that reads it
    /// says.
    #[cfg(all(feature = "codec-declare", feature = "declare-token", wz_token_lists))]
    fn said_alone(face: &PeerTables<Lent>, id: u64) -> bool {
        known(face, id).said_alone()
    }

    /// The token `face` holds under `id`, not 0, as a walk reads it.
    #[cfg(all(feature = "codec-declare", feature = "declare-token", wz_token_lists))]
    fn known(
        face: &PeerTables<Lent>,
        id: u64,
    ) -> crate::declare::liveliness_subscriber::KnownToken<'_> {
        let every = crate::keyexpr_match::AskedKey::new("**");
        let past = crate::wire_id::EntityId::MAX;
        let token = face.tokens().next_known_token(&every, past, Some(id - 1));
        let token = token.expect("a token past the id before its own");
        assert_eq!(token.id, id);
        token
    }

    /// The rows of a peer whose tables are let go of whole leave the lists of their keys, which another
    /// face's rows are on still. Turned red by a reset or a drop that leaves a row named.
    #[cfg(all(feature = "codec-declare", feature = "declare-token", wz_token_lists))]
    #[test]
    fn a_peer_let_go_of_whole_leaves_its_keys_lists() {
        use crate::declare::liveliness_subscriber::TokenNews;
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support::decl_token;

        let space = keys(1024);
        pools(16, space);
        let keys = LentKeys::from(space);
        let mut faces = [0, 1, 2].map(|place| {
            let limits = SessionLimits::defaults();
            let mut face = PeerTables::<Lent>::lent(&mut arena(1 << 16), space, rows(1), &limits)
                .expect("the arena has the rows");
            face.set_place(place);
            let PeerTablesMut {
                subscribers,
                remote,
                ..
            } = face.views_mut();
            let body = DeclareOwnedVariant::CodecZenohDeclToken(decl_token(4, 0, Some("demo/a")));
            let spaces = subscribers.into_shared().mapping_spaces();
            let mut news = TokenNews::default();
            assert!(remote
                .into_tokens()
                .take_token(&body, spaces, false, &mut news));
            Some(face)
        });
        let listed = || {
            // SAFETY: no row changes while the list is read.
            unsafe { tokens_on(&keys, "demo/a") }
                .filter_map(|row| match row {
                    TokenRow::Peer { face, .. } => Some(face),
                    TokenRow::Own(_) => None,
                })
                .collect::<std::vec::Vec<usize>>()
        };
        assert_eq!(listed(), [2, 1, 0]);
        faces[1] = None;
        assert_eq!(listed(), [2, 0]);
        assert!(!said_alone(faces[0].as_ref().expect("held"), 4));
        faces[2] = None;
        assert_eq!(listed(), [0]);
        assert!(said_alone(faces[0].as_ref().expect("held"), 4));
        faces[0] = None;
        assert!(listed().is_empty());
        assert_eq!(space.counts().used, 0);
    }

    fn lent(rows: PeerRows) -> PeerTables<Lent> {
        let keys = keys(1024);
        pools(16, keys);
        PeerTables::<Lent>::lent(&mut arena(1 << 16), keys, rows, &SessionLimits::defaults())
            .expect("the arena has the rows")
    }

    /// A peer's tables of the region policy and their key arena, as a region of the build's shape
    /// lays them out.
    struct OnePeer {
        tables: PeerTables<Region>,
        keys: crate::key_arena::KeyArena<4096>,
    }

    // SAFETY: every field is `ZeroEmpty`.
    unsafe impl ZeroEmpty for OnePeer {}

    /// A zeroed `OnePeer` whose tables are handed the key arena as a region's set hands it, given
    /// back by [`free_one_peer`].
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
        // SAFETY: the tables field alone, projected from the block.
        unsafe {
            let tables = &mut *core::ptr::addr_of_mut!((*block).tables);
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

    /// A peer's tables of the region policy of all zero bytes, handed the key arena by their set,
    /// keep no rows of Finals, in no byte: the region's session owes its peer's queries' Finals in
    /// the queryables' plane. Turned red by rows that come back into the region's tables, or by a
    /// zero field that is not an empty one.
    #[test]
    fn region_peer_tables_of_zero_bytes_keep_no_stage() {
        let (peer, layout) = one_peer();
        // SAFETY: the tables field alone, projected from the block.
        let tables = unsafe { &mut *core::ptr::addr_of_mut!((*peer).tables) };
        assert_eq!(
            core::mem::size_of_val(&tables.finals),
            0,
            "no stage of Finals"
        );
        assert_eq!(tables.queries.requester(), None);
        tables.limit_to(&SessionLimits::BUILD);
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

    /// A peer's lent tables lie where their description counts them: the rows of the queries
    /// answered at the offset the plan says, holding its count; the lines summed are what
    /// `arena_bytes` counts, the tables keeping no room to compose keys in. Turned red by a line of
    /// another count, or by the rows left out of the description.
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
        assert_eq!(lines.seq_lines().len(), 2, "the Finals' two lines");
        assert!(lines
            .seq_lines()
            .iter()
            .all(|line| line.count == RowCount::Finals));
        // SAFETY: the lines are the lent tables' own description, read and not written.
        let laid = unsafe {
            crate::bounded::assert_lent_as_described(
                NonNull::from(&tables).cast::<u8>(),
                core::mem::size_of::<PeerTables<Lent>>(),
                lines.seq_lines(),
                &rows.counts(),
            )
        };
        assert_eq!(Some(laid), PeerTables::<Lent>::arena_bytes(rows));
        assert_eq!(memory.high_water(), laid);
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
            assert!(tables.finals.arrive(PEER_LINK, 1, 0));
            tables.finals.owe(PEER_LINK, 1, QosLevel::DEFAULT);
            assert!(!tables.finals.has_room(), "one row of Finals");
        }
        // SAFETY: `init_in` wrote the whole tables into `place`, and they are dropped once.
        unsafe { place.assume_init_drop() };
    }

    /// Tables of the lent policy made by their place written zero, then lent their rows and held
    /// to the session's limits, are the tables `init_in` writes and lends: the same bytes of the
    /// arena, one row of each table that bounds them, and a subscriber the peer declares held in
    /// the session's pools and matched. Turned red by a table of the lent policy whose zero bytes
    /// are not an empty one (a pooled head that takes no row of its pool), or by a bound the
    /// session's limits leave unstated.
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
        assert_eq!(zeroed.finals.len(), 0);
        #[cfg(feature = "storage-profile")]
        assert_eq!(zeroed.remote_subscribers().declared_count(), 0);
        zeroed
            .lend_rows(&mut memory, zero_keys, rows, &limits)
            .expect("the arena has the rows");
        assert_eq!(
            memory.high_water(),
            written_memory.high_water(),
            "the same tables lent in the same order take the same bytes"
        );
        for tables in [&mut *written, &mut *zeroed] {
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
                assert!(tables.remote_subscribers().has_matching("demo/z/1"));
                assert_eq!(tables.remote_subscribers().declared_count(), 1);
            }
            #[cfg(feature = "peer-row-pools")]
            for keys in [written_keys, zero_keys] {
                assert_eq!(
                    peer_pool_counts(keys)
                        .expect("shared pools")
                        .declarations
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
        let over = rows(caps::MAX_PENDING_FINALS + 1);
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

    /// One `Final` lent: the next query is refused while it is owed, and letting go of it leaves
    /// the row the arena lent, so the next is taken.
    #[test]
    fn a_lent_peer_refuses_past_its_rows_and_keeps_them_across_a_drain() {
        let mut tables = lent(rows(1));
        assert!(tables.finals.has_room());
        assert!(tables.finals.arrive(PEER_LINK, 1, 0));
        let _ = tables
            .finals
            .keeping_finals(|finals| finals.end_owing(PEER_LINK, 1, QosLevel::DEFAULT));
        assert!(!tables.finals.has_room(), "the one row holds a Final");
        let mut owed = 0;
        tables.finals.take_owed(PEER_LINK, |_, _| owed += 1);
        assert_eq!(owed, 1);
        assert!(
            tables.finals.has_room(),
            "letting go of what is owed keeps the row the arena lent"
        );
        assert!(tables.finals.arrive(PEER_LINK, 2, 0));
        tables.finals.owe(PEER_LINK, 2, QosLevel::DEFAULT);
        assert_eq!(tables.finals.len(), 1);
    }

    /// An interest the peer asks keeps its key in the key arena the tables were handed, though
    /// the tables' rows are lent after the arena is handed (`PeerTables::lend_rows`): the row is
    /// held with its key.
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
            crate::pubsub::SubInterestAsk {
                interest_id: 7,
                pattern: Some("demo/**"),
                aggregate: false,
                current: true,
                future: true,
            },
            &crate::declare_reply_sink::Unanswered,
        );
        assert_eq!(
            keys.counts().used,
            block_bytes("demo/**".len()).expect("a short key"),
            "the interest's row keeps its key in the arena"
        );
    }

    /// An Interest whose peer filled the key arena is refused its row, as the peer's declarations are,
    /// while one of the session's own keys finds room. Turned red by an Interest kept as the session's
    /// own keys are, with which a peer takes what its declarations leave.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber",
        feature = "interest-future"
    ))]
    #[test]
    fn a_peers_interest_takes_none_of_the_room_its_declarations_leave() {
        use crate::pubsub::SubscriberTable;
        use crate::sink::BoxedSink;

        let keys = keys(1_024);
        pools(4, keys);
        let mut tables = PeerTables::<Lent>::lent(
            &mut arena(1 << 16),
            keys,
            rows(1),
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows");
        let theirs: std::vec::Vec<_> = (0..)
            .map_while(|n| {
                crate::id_map::peer_key_text_within::<Lent>(
                    &tables.keys,
                    &std::format!("demo/{n:0>3}"),
                    SessionLimits::defaults().max_keyexpr_bytes_held(),
                )
                .ok()
            })
            .collect();
        let used = keys.counts().used;
        assert!(used > 1_024 / 8 * 7, "CONTROL: the arena is nearly full");
        let mut table = SubscriberTable::<BoxedSink>::default();
        table.respond_to_subscriber_interest_borrowed(
            crate::table_view::TableViewMut::new(&mut tables.subscribers, &tables.keys),
            crate::pubsub::SubInterestAsk {
                interest_id: 7,
                pattern: Some("ask/**"),
                aggregate: false,
                current: true,
                future: true,
            },
            &crate::declare_reply_sink::Unanswered,
        );
        assert_eq!(keys.counts().used, used, "the Interest took none of it");
        assert!(keys.key("demo/own").is_ok(), "the session's own does");
        drop(theirs);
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
            tables.remote_subscribers_mut(),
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
            None::<&crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
            (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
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
        assert!(tables.remote_subscribers().has_matching("demo/sub/x"));
        assert!(!tables.remote_subscribers().has_matching("demo/other"));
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

    /// The peer aliases under `id` in `tables` the key its alias `base` names with `suffix` after
    /// it: a key the side composes in `room`, its session's, before it keeps it.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    fn declare_composed(
        tables: &mut PeerTables<Lent>,
        room: &mut crate::wireexpr_resolve::ComposeInline,
        id: u64,
        base: u16,
        suffix: &str,
    ) {
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use crate::wireexpr_resolve::ComposeRoom;
        use wz_codecs::wireexpr::WireexprOwnedVariant;
        use wz_session_core_test_support as fx;

        let mut decl = fx::decl_kexpr(id, suffix);
        match &mut decl.keyexpr.body {
            WireexprOwnedVariant::WireexprLocal(arm) => arm.id = base,
            WireexprOwnedVariant::WireexprNonlocal(_) => unreachable!("the fixture's arm"),
        }
        tables.subscribers.absorb_declare(
            &tables.keys,
            &DeclareOwnedVariant::CodecZenohDeclKexpr(decl),
            None::<&crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
            room.buffer(&mut Default::default()),
        );
    }

    /// The peers of two faces of one session compose the keys they alias in turn, each over an
    /// alias of its own: each reads back the key it composed, whichever composed last, and the
    /// key arena keeps one block of each. Turned red by a key composed over what another face
    /// composed before it, or one left in the room from an earlier compose.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    #[test]
    fn two_faces_compose_the_keys_they_alias_in_turn_each_its_own() {
        let keys = keys(1024);
        pools(8, keys);
        let lent = || {
            PeerTables::<Lent>::lent(
                &mut arena(1 << 16),
                keys,
                rows(1),
                &SessionLimits::defaults(),
            )
            .expect("the arena has the rows")
        };
        let (mut first, mut second) = (lent(), lent());
        declare_alias(&mut first, 3, "first/base");
        declare_alias(&mut second, 3, "second/longer/base");
        let mut room = crate::wireexpr_resolve::ComposeInline::default();
        declare_composed(&mut second, &mut room, 4, 3, "/y");
        declare_composed(&mut first, &mut room, 4, 3, "/x");
        declare_composed(&mut first, &mut room, 5, 4, "/z");
        let alias = |tables: &PeerTables<Lent>, id| {
            tables.subscribers.resolve_inbound_mapping(&tables.keys, id)
        };
        assert_eq!(alias(&first, 4).as_deref(), Some("first/base/x"));
        assert_eq!(alias(&second, 4).as_deref(), Some("second/longer/base/y"));
        assert_eq!(alias(&first, 5).as_deref(), Some("first/base/x/z"));
        assert_eq!(
            alias(&second, 5),
            None,
            "CONTROL: the second peer aliased no 5"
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
                tables.remote_subscribers().declared_count(),
                tables.remote_subscribers().refusals(),
                keys.counts().refused,
            ),
            (1, 1, 1),
            "(declarations held, refused by the table, keys the arena refused)"
        );
        assert!(
            !tables
                .remote_subscribers()
                .iter_declared()
                .any(|(_, key)| key == "demo/k/2"),
            "the refused declaration is not held"
        );
        assert!(
            tables.remote_subscribers().has_matching("demo/k/2"),
            "rows that miss it reach its key, so a write on it is not lost"
        );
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
            tables.remote_subscribers_mut(),
            &DeclareOwnedVariant::CodecZenohUndeclSubscriber(fx::undecl_subscriber(1)),
            &none,
        );
        declare_subscriber(&mut table, &mut tables, 2, "demo/k/2");
        assert_eq!(tables.remote_subscribers().declared_count(), 1);
        assert!(
            tables
                .remote_subscribers()
                .iter_declared()
                .any(|(_, key)| key == "demo/k/2"),
            "the block the withdrawal gave back holds the next key"
        );
    }

    /// A peer's aliases of a text the session keeps hold the session's block of it: an arena of
    /// room for that one block binds both, which read back as declared after the session's own
    /// key is gone. Turned red by an alias whose key text takes a block of its own, which the full
    /// arena refuses and counts.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    #[test]
    fn a_peers_alias_of_an_interned_text_takes_no_block() {
        use crate::key_arena::block_bytes;

        if caps::MAX_PEER_KEYEXPR_ALIASES < 2 {
            // A table of one alias refuses the second by itself.
            return;
        }
        let block = block_bytes("demo/shared".len()).expect("short");
        let keys = keys(block);
        pools(4, keys);
        let mut tables = PeerTables::<Lent>::lent(
            &mut arena(1 << 16),
            keys,
            rows(1),
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows");
        let own = keys.key("demo/shared").expect("the one block");
        declare_alias(&mut tables, 3, "demo/shared");
        declare_alias(&mut tables, 4, "demo/shared");
        assert_eq!(
            (
                tables.subscribers.alias_count(&tables.keys),
                tables.subscribers.alias_refusals(&tables.keys),
                keys.counts().refused,
            ),
            (2, 0, 0),
            "(aliases bound, refused by the table, keys the arena refused)"
        );
        assert_eq!(keys.counts().used, block, "one block for the text");
        drop(own);
        assert_eq!(
            tables
                .subscribers
                .resolve_inbound_mapping(&tables.keys, 4)
                .as_deref(),
            Some("demo/shared"),
            "the aliases hold the block"
        );
        assert_eq!(keys.counts().used, block);
        tables.forget_peer();
        assert_eq!(keys.counts().used, 0, "the last holder gave it back");
    }

    /// One peer holds an alias under every id the wire names, declared in no order, each read back
    /// with the key it was declared under; the last id declared again takes its new key and no row,
    /// and an id withdrawn names nothing until it is declared again. Turned red by a pool that names a
    /// row fewer than the ids, or a lookup that walks into another id's row.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber",
        feature = "peer-row-pools"
    ))]
    #[test]
    fn one_peer_holds_an_alias_under_every_id_the_wire_names() {
        use crate::row_pool::{MAX_POOL_ROWS, OWN_ROWS};
        use crate::transport_profile::owned::DeclareOwnedVariant;
        use wz_session_core_test_support as fx;

        const IDS: u16 = u16::MAX;
        const KEYS: [&str; 3] = ["demo/one", "demo/two", "demo/three"];
        if caps::MAX_PEER_KEYEXPR_ALIASES < usize::from(IDS) {
            // The table's own bound refuses before the ids are all held.
            return;
        }
        let keys = keys(1024);
        let shared = PeerPoolRows {
            aliases: OWN_ROWS,
            shared_aliases: MAX_POOL_ROWS - OWN_ROWS,
            ..PeerPoolRows::default()
        };
        lend_peer_pools(
            &mut arena(shared.arena_bytes().expect("a pool's most rows")),
            keys,
            shared,
            true,
        )
        .expect("the arena is the pools' span");
        let mut tables = PeerTables::<Lent>::lent(
            &mut arena(1 << 16),
            keys,
            rows(1),
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows");
        let key_of = |id: u16| KEYS[usize::from(id) % KEYS.len()];
        // An odd factor takes each id to another, and none but zero to zero.
        for id in (1..=IDS).map(|at| at.wrapping_mul(40_503)) {
            declare_alias(&mut tables, u64::from(id), key_of(id));
        }
        let held = |tables: &PeerTables<Lent>| {
            (
                tables.subscribers.alias_count(&tables.keys),
                tables.subscribers.alias_refusals(&tables.keys),
            )
        };
        let named = |tables: &PeerTables<Lent>, id: u16| {
            tables
                .subscribers
                .resolve_inbound_mapping(&tables.keys, id)
                .as_deref()
                .map(std::string::ToString::to_string)
        };
        assert_eq!(held(&tables), (usize::from(IDS), 0));
        for id in 1..=IDS {
            assert_eq!(named(&tables, id).as_deref(), Some(key_of(id)), "id {id}");
        }
        declare_alias(&mut tables, u64::from(IDS), "demo/again");
        assert_eq!(named(&tables, IDS).as_deref(), Some("demo/again"));
        assert_eq!(held(&tables), (usize::from(IDS), 0), "in the row it had");
        for id in [1, IDS] {
            tables.subscribers.absorb_declare(
                &tables.keys,
                &DeclareOwnedVariant::CodecZenohUndeclKexpr(fx::undecl_kexpr(u64::from(id))),
                None::<&crate::wireexpr_resolve::OwnSpace<'_, crate::bounded::Static>>,
                (&mut crate::wireexpr_resolve::KeyexprBuf::new()).into(),
            );
            assert_eq!(named(&tables, id), None, "id {id} withdrawn");
        }
        assert_eq!(held(&tables), (usize::from(IDS) - 2, 0));
        declare_alias(&mut tables, u64::from(IDS), "demo/one");
        assert_eq!(named(&tables, IDS).as_deref(), Some("demo/one"));
        tables.forget_peer();
        assert_eq!(held(&tables).0, 0);
        assert_eq!(keys.counts().used, 0, "every key was given back");
    }

    /// A peer's declaration of a text the session keeps holds the session's block of it: an arena
    /// of room for that one block keeps the declaration, and refuses one of another text. Turned
    /// red by a declaration whose key text takes a block of its own.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    #[test]
    fn a_peers_declaration_of_an_interned_text_takes_no_block() {
        use crate::key_arena::block_bytes;

        if caps::MAX_REMOTE_DECLS < 2 {
            // A table of one row refuses the second declaration by itself.
            return;
        }
        let block = block_bytes("demo/sub/shared".len()).expect("short");
        let keys = keys(block);
        pools(4, keys);
        let mut tables = PeerTables::<Lent>::lent(
            &mut arena(1 << 16),
            keys,
            rows(1),
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows");
        let mut table = RemoteSubscribers::default();
        let own = keys.key("demo/sub/shared").expect("the one block");
        declare_subscriber(&mut table, &mut tables, 1, "demo/sub/shared");
        declare_subscriber(&mut table, &mut tables, 2, "demo/sub/other");
        assert_eq!(
            (
                tables.remote_subscribers().declared_count(),
                tables.remote_subscribers().refusals(),
                keys.counts().refused,
            ),
            (1, 1, 1),
            "(declarations held, refused by the table, keys the arena refused)"
        );
        assert!(tables.remote_subscribers().has_matching("demo/sub/shared"));
        assert_eq!(keys.counts().used, block, "one block for the text");
        drop(own);
        assert_eq!(keys.counts().used, block, "the declaration holds the block");
        tables.forget_peer();
        assert_eq!(keys.counts().used, 0, "the last holder gave it back");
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
        // A bound the test fills, stated below the pool's rows.
        let bound = caps::MAX_REMOTE_DECLS.min(64);
        let mut limits = SessionLimits::defaults();
        limits
            .select_max_remote_decls(crate::limit_binding::Quota::at_most(bound))
            .expect("the build's domain holds it");
        let keys = keys((bound + 1) * crate::key_arena::block_bytes(16).expect("short"));
        pools(bound + 1, keys);
        let mut faces = [
            PeerTables::<Lent>::lent(&mut arena(1 << 16), keys, rows(1), &limits)
                .expect("the arena has the rows"),
        ];
        let mut table = RemoteSubscribers::default();
        for id in 1..=bound as u64 + 1 {
            declare_subscriber(
                &mut table,
                &mut faces[0],
                id,
                &std::format!("demo/one/{id}"),
            );
        }
        let counts = peer_pool_counts(keys).expect("the session lent its pools");
        assert_eq!(
            (counts.declarations.used, counts.declarations.refused),
            (bound, 0),
            "the face's rows lie in the pool, the pool refusing none"
        );
        assert_eq!(
            (
                faces[0].remote_subscribers().declared_count(),
                faces[0].remote_subscribers().refusals()
            ),
            (bound, 1),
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
                .declarations
                .used,
            FACES * 2
        );
        for (n, tables) in faces.iter().enumerate() {
            assert_eq!(
                (
                    tables.remote_subscribers().declared_count(),
                    tables.remote_subscribers().refusals()
                ),
                (2, 0),
                "face {n} holds both of its peer's subscribers"
            );
            assert!(tables
                .remote_subscribers()
                .has_matching(&std::format!("demo/{n}/2")));
            assert!(!tables
                .remote_subscribers()
                .has_matching(&std::format!("demo/{}/1", n + 1)));
        }
        declare_subscriber(&mut table, &mut faces[3], 3, "demo/3/3");
        assert_eq!(
            (
                faces[3].remote_subscribers().declared_count(),
                faces[3].remote_subscribers().refusals(),
                peer_pool_counts(keys)
                    .expect("shared pools")
                    .declarations
                    .refused,
            ),
            (2, 1, 1),
            "(held, refused by the face's table, refused by the pool)"
        );
        assert!(
            !faces[3]
                .remote_subscribers()
                .iter_declared()
                .any(|(_, key)| key == "demo/3/3"),
            "the refused declaration is not held"
        );
        assert!(
            faces[3].remote_subscribers().has_matching("demo/3/3"),
            "rows that miss it reach its key, so a write on it is not lost"
        );
        for (n, tables) in faces.iter().enumerate() {
            assert_eq!(
                tables.remote_subscribers().declared_count(),
                2,
                "face {n} kept its rows"
            );
        }
        let none: hashbrown::HashMap<u64, std::string::String> = hashbrown::HashMap::new();
        let face = &mut faces[6];
        table.dispatch_declare(
            face.remote_subscribers_mut(),
            &DeclareOwnedVariant::CodecZenohUndeclSubscriber(fx::undecl_subscriber(1)),
            &none,
        );
        declare_subscriber(&mut table, &mut faces[3], 3, "demo/3/3");
        assert!(
            faces[3]
                .remote_subscribers()
                .iter_declared()
                .any(|(_, key)| key == "demo/3/3"),
            "the row face 6's peer withdrew holds face 3's next subscriber"
        );
        assert_eq!(
            peer_pool_counts(keys)
                .expect("shared pools")
                .declarations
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
            crate::pubsub::SubInterestAsk {
                interest_id: 7,
                pattern: Some("demo/a/**"),
                aggregate: false,
                current: true,
                future: true,
            },
            &crate::declare_reply_sink::Unanswered,
        );
        declare_alias(&mut faces[1], 1, "demo/b/alias");
        declare_subscriber(&mut table, &mut faces[1], 1, "demo/b/1");
        let held = peer_pool_counts(keys).expect("shared pools");
        assert_eq!(
            (
                held.aliases.used,
                held.declarations.used,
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
                left.declarations.used,
                left.interests.used
            ),
            (1, 1, 0),
            "the forgotten peer's rows went back, and only those"
        );
        assert!(faces[1].remote_subscribers().has_matching("demo/b/1"));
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
        assert_eq!(faces[0].remote_subscribers().declared_count(), 3);
        assert_eq!(
            peer_pool_counts(keys)
                .expect("shared pools")
                .declarations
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
                tables.remote_subscribers().declared_count(),
                tables.remote_subscribers().refusals()
            ),
            (0, 1)
        );
    }

    /// Tables handed another key arena give the rows they reach through the keys back to the one
    /// they had, whose rows the new handle does not reach; in a build whose tables keep their rows
    /// themselves the rows stand, and each key goes back to the arena it was taken of with its row.
    /// A handle that names no space says it lent none. Turned red by a handle of a space that says
    /// it lends nothing, by a change of the handle that gives no pooled row back, or by a key given
    /// back to an arena it was not taken of.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-declare",
        feature = "declare-subscriber"
    ))]
    #[test]
    fn tables_handed_another_key_arena_give_their_rows_back_to_the_first() {
        assert!(!LentKeys::default().lends_rows(), "no space, no row");
        let (first, second) = (keys(256), keys(256));
        pools(4, first);
        pools(4, second);
        let mut tables = PeerTables::<Lent>::default();
        tables.keep_keys_in(LentKeys::from(first));
        let mut table = RemoteSubscribers::default();
        declare_alias(&mut tables, 3, "demo/alias");
        declare_subscriber(&mut table, &mut tables, 1, "demo/sub/x");
        assert!(first.counts().used > 0, "CONTROL: the first keeps the keys");
        tables.keep_keys_in(LentKeys::from(second));
        let pooled = cfg!(feature = "peer-row-pools");
        assert_eq!(first.counts().used == 0, pooled, "the pooled rows' keys");
        assert_eq!(
            tables.remote_subscribers().declared_count(),
            usize::from(!pooled)
        );
        declare_subscriber(&mut table, &mut tables, 2, "demo/sub/y");
        assert!(second.counts().used > 0, "the second keeps what comes next");
        drop(tables);
        assert_eq!(
            (first.counts().used, second.counts().used),
            (0, 0),
            "each key back in its own arena"
        );
    }

    /// A set's tables keep their keys through the set's one handle: the description names one
    /// place a plan lends the key arena to, the set's own, and no table of the set another.
    /// Turned red by a table that keeps a handle of its own (a second key line).
    #[test]
    fn a_set_names_one_key_handle_its_tables_share() {
        let lines = PeerTables::<Lent>::places(0);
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
        let together: [*const LentKeys; 2] = [views.subscribers.parts().1, views.remote.parts().1];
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
