// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The application-layer observer of the session-slot profile: what the
//! APPLICATION registers, and nothing a peer writes (fixed-memory step S9a,
//! decision Q7).
//!
//! `crate::observer::ApplicationLayerObserver` is the AP's: one per session,
//! holding every registry including the tables its peer fills. Under
//! `session-slot` a process serves several sessions from one set of application
//! registrations, so the shape splits by who writes the table:
//!
//! - HERE, once per process: the subscriber table, the queryable table, the
//!   local tokens, the switchboard, and the observer lists of the declaration
//!   registries (what the application listens to);
//! - in each session's SLOT ([`crate::peer_tables::PeerTables`], reached through
//!   `SlotRef::peers`): the peer's keyexpr aliases, its declarations, its
//!   interests, the replies and `Final`s its queries owe, the answers to its
//!   liveliness interests. A wire id is scoped by its session, so these cannot
//!   be shared, and a flood of one session's must stay that session's;
//! - beside each session, caller-supplied ([`crate::slot_observer::Requesters`]): the requester-side
//!   pending queries, which the application writes and whose request ids are
//!   minted per session. They are generic over the application's reply sink, so
//!   the owner of the session (the image) types them; a heap-closure sink makes
//!   them the AP's, a closed enum makes them allocation-free.
//!
//! Every dispatch and drain takes the session's tables as an argument, so the one
//! observer serves every slot and never holds a session's state between calls.
//! The order and the rules are the AP observer's, step for step (the subscriber
//! side first so a `DeclKexpr` binds before the planes that resolve through it;
//! a liveliness get's replies claimed before the token planes see them; every
//! Reply drained before the `Final` that terminates it).

// `Requesters` is generic over the application's reply sink and names no heap
// type, and neither is [`SlotObserverOf`]: the sinks it registers are the types an
// [`ObserverSinks`] names, the liveliness listeners among them. The switchboard's registry
// is the heap's table (an image without a heap dispatches through the static `match` its
// codegen writes), so it sits behind `alloc`; the token planes are lent as the tables are.
use core::mem::MaybeUninit;

use crate::bounded::{Arena, LendRefused, Lent, Profile, Storage};
use crate::caps;
use crate::decl_sink::{DeclSink, UndeclSink};
#[cfg(feature = "liveliness-token")]
use crate::declare::liveliness::LivelinessRegistry;
#[cfg(feature = "liveliness-get")]
use crate::declare::liveliness_get::LivelinessGetRegistry;
use crate::declare::liveliness_sample::LivelinessSampleSink;
use crate::declare::liveliness_subscriber::LivelinessDelivered;
#[cfg(feature = "liveliness-subscriber")]
use crate::declare::liveliness_subscriber::{
    LivelinessSubscriberTable, LocalLivelinessSubscribers,
};
#[cfg(feature = "liveliness-token")]
use crate::declare::local_token::LocalTokenRegistry;
#[cfg(feature = "declare-queryable")]
use crate::declare::queryable::RemoteQueryableTable;
#[cfg(feature = "declare-subscriber")]
use crate::declare::subscriber::RemoteSubscriberTable;
use crate::declare::{DefaultMatchingReport, MatchingReport};
use crate::driver_loop::IterationEvent;
use crate::key_arena::KeySpace;
use crate::limit_binding::{Quota, UnlentRows};
use crate::peer_tables::PeerTables;
/// The session's own subscribers as the observer's paths read them, from the table of either
/// storage profile or the session's one table set.
pub use crate::pubsub::LocalSubscribers;
use crate::pubsub::{SubscriberTable, SubscriptionId};
#[cfg(feature = "query-queryable")]
use crate::query::{LocalQueryables, QueryDelivered, QueryableRegistry};
use crate::query_sink::QuerySink;
use crate::reply::ReplyRegistry;
use crate::reply_sink::ReplySink;
#[cfg(feature = "query-queryable")]
use crate::reply_stage::{FinalStaging, ReplyStaging};
use crate::response_sink::{DeclareReplySink, LivelinessGetPrune, ResponseSink};
use crate::session_tables::{RowCallbacks, SessionTables, TableRows};
use crate::sink::{SampleDelivery, SampleSink};
#[cfg(all(feature = "alloc", feature = "switchboard"))]
use crate::switchboard::{EventInjector, SwitchboardRegistry};

/// The requester-side registries of ONE session: the pending `z_get`s and, with
/// `liveliness-get`, the pending liveliness snapshots. Written by the
/// application when it asks and completed by the peer's answer, and keyed by
/// request and interest ids this session minted, so two sessions' ids collide in
/// one registry: each session has its own, placed beside its slot by whoever owns
/// the session.
///
/// `P` is the storage of both registries: the build's [`Profile`], or [`Lent`] for the
/// requesters of one face of a session whose rows its arena lent at its open
/// ([`Requesters::lent`]).
pub struct Requesters<R: ReplySink, G: ReplySink, P: Storage = Profile> {
    /// The pending queries (`z_get`), bounded by [`crate::caps::MAX_PENDING_QUERIES`].
    pub replies: ReplyRegistry<R, P>,
    /// The pending liveliness snapshots, bounded by
    /// [`crate::caps::MAX_PENDING_LIVELINESS_GETS`].
    #[cfg(feature = "liveliness-get")]
    pub liveliness_gets: LivelinessGetRegistry<G, P>,
    #[cfg(not(feature = "liveliness-get"))]
    _gets: core::marker::PhantomData<G>,
}

impl<R: ReplySink, G: ReplySink> Requesters<R, G> {
    /// No query pending.
    pub fn new() -> Self {
        Self {
            replies: ReplyRegistry::with_sink_backing(),
            #[cfg(feature = "liveliness-get")]
            liveliness_gets: LivelinessGetRegistry::with_sink_backing(),
            #[cfg(not(feature = "liveliness-get"))]
            _gets: core::marker::PhantomData,
        }
    }

    /// [`Self::new`], each registry held to the limits `limits` states ([`Self::limit_to`]).
    pub fn with_limits(limits: &crate::limits::SessionLimits) -> Self {
        let mut requesters = Self::new();
        requesters.limit_to(limits);
        requesters
    }
}

/// How many rows each registry of [`Requesters`] of the lent policy is lent
/// ([`Requesters::lent`]): the values of their limits the session's open resolved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RequesterRows {
    /// The pending queries (`MAX_PENDING_QUERIES`).
    pub queries: usize,
    /// The pending liveliness snapshots (`MAX_PENDING_LIVELINESS_GETS`); lent none in a build
    /// without `liveliness-get`.
    pub liveliness_gets: usize,
}

/// The rows of a [`Requesters`] of a policy a description places, which a region lays out beside
/// it: each registry's, at the build's bounds.
pub struct RequesterRegionRows<
    R: ReplySink,
    G: ReplySink,
    P: crate::bounded::LaidOut = crate::bounded::Region,
> {
    replies: crate::reply::ReplyRegistryRows<R, P>,
    #[cfg(feature = "liveliness-get")]
    liveliness_gets: crate::declare::liveliness_get::LivelinessGetRows<G>,
    _gets: core::marker::PhantomData<G>,
}

// SAFETY: each field is rows of `MaybeUninit` (`ZeroEmpty`) or no bytes, holding no value until
// placed.
unsafe impl<R: ReplySink, G: ReplySink, P: crate::bounded::LaidOut> crate::bounded::ZeroEmpty
    for RequesterRegionRows<R, G, P>
{
}

/// The lines a description holds for one [`Requesters`], at most: the pending queries' and, with
/// `liveliness-get`, the pending snapshots' and their markers'.
pub const REQUESTER_LINES: usize = crate::reply::REPLY_REGISTRY_LINES + 2;

impl RequesterRows {
    /// The counts the lines of the requesters' description are lent ([`Requesters::places`]).
    pub const fn counts(&self) -> crate::bounded::RowCounts {
        crate::bounded::RowCounts::NONE
            .with(crate::bounded::RowCount::Queries, self.queries)
            .with(
                crate::bounded::RowCount::LivelinessGets,
                self.liveliness_gets,
            )
    }
}

impl<R: ReplySink, G: ReplySink, P: crate::bounded::LaidOut> Requesters<R, G, P> {
    /// The description of requesters at `at` and, in a region, their [`RequesterRegionRows`] at
    /// `rows`: each registry's lines, and the queries' handle to the key arena. The registries are
    /// written as [`Default`] makes them before they are placed or lent, and held to the session's
    /// limits after ([`Self::limit_to`]).
    pub const fn places(at: usize, rows: usize) -> crate::bounded::RegionLines<REQUESTER_LINES> {
        let lines = crate::bounded::RegionLines::EMPTY.with(
            &ReplyRegistry::<R, P>::places(
                at.wrapping_add(core::mem::offset_of!(Self, replies)),
                rows.wrapping_add(core::mem::offset_of!(RequesterRegionRows<R, G, P>, replies)),
            ),
            0,
        );
        #[cfg(feature = "liveliness-get")]
        let lines = lines.with(
            &LivelinessGetRegistry::<G, P>::places(
                at.wrapping_add(core::mem::offset_of!(Self, liveliness_gets)),
                rows.wrapping_add(core::mem::offset_of!(
                    RequesterRegionRows<R, G, P>,
                    liveliness_gets
                )),
            ),
            0,
        );
        lines
    }
}

#[cfg(all(test, feature = "alloc"))]
mod requester_region_tests {
    use super::{RequesterRegionRows, Requesters, REQUESTER_LINES};
    use crate::bounded::Region;
    use crate::caps;
    use crate::reply_sink::BoxedReplySink;

    type RegionRequesters = Requesters<BoxedReplySink, BoxedReplySink, Region>;

    /// The requesters' description names the pending queries' rows at the build's bound, the
    /// snapshots' two tables where the build keeps them, and one handle to the key arena, each
    /// row line inside the rows laid out for them. Turned red by a line of the wrong bound, a
    /// missing table, or rows placed outside `RequesterRegionRows`.
    #[test]
    fn region_requesters_describe_each_registrys_rows_inside_their_rows() {
        const AT: usize = 64;
        const ROWS: usize = AT + core::mem::size_of::<RegionRequesters>();
        let lines = RegionRequesters::places(AT, ROWS);
        let seqs = lines.seq_lines();
        let snapshots = cfg!(feature = "liveliness-get");
        assert_eq!(seqs.len(), 1 + 2 * usize::from(snapshots));
        assert!(seqs.len() <= REQUESTER_LINES);
        assert_eq!(seqs[0].room as usize, caps::MAX_PENDING_QUERIES);
        if snapshots {
            assert_eq!(seqs[1].room as usize, caps::MAX_PENDING_LIVELINESS_GETS);
            assert_eq!(seqs[2].room as usize, caps::MAX_PENDING_LIVELINESS_GETS);
        }
        assert_eq!(lines.key_lines().len(), 1);
        let end =
            ROWS + core::mem::size_of::<RequesterRegionRows<BoxedReplySink, BoxedReplySink>>();
        for line in seqs {
            assert!(
                (AT..ROWS).contains(&(line.seq as usize)),
                "a table lies in the requesters"
            );
            assert!(
                (ROWS..end).contains(&(line.rows as usize)),
                "its rows lie in their rows"
            );
        }
    }

    /// Requesters of the lent policy are lent through the description a region places them by: each
    /// registry's rows lie where the plan's count says, none meet, each holds its count, and the
    /// arena took what `arena_bytes` counted; the region's description states the same lines but
    /// for where they lie. Turned red by a registry's line of another count or another bound, or
    /// by `arena_bytes` counting what the lend does not take.
    #[test]
    fn lent_requesters_lie_where_their_description_counts_them() {
        use super::lent_tests::{arena, keys};
        use super::RequesterRows;
        use crate::bounded::Lent;
        type LentRequesters = Requesters<BoxedReplySink, BoxedReplySink, Lent>;
        let rows = RequesterRows {
            queries: caps::MAX_PENDING_QUERIES.min(2),
            liveliness_gets: caps::MAX_PENDING_LIVELINESS_GETS.min(1),
        };
        let bytes = LentRequesters::arena_bytes(rows).expect("small");
        let mut arena = arena(bytes);
        let requesters = LentRequesters::lent(
            &mut arena,
            keys(256),
            rows,
            &crate::limits::SessionLimits::defaults(),
        )
        .expect("the rows the plan counted");
        assert_eq!(arena.high_water(), bytes);
        let lines = LentRequesters::places(0, 0);
        let region = RegionRequesters::places(0, 0);
        assert_eq!(lines.seq_lines().len(), region.seq_lines().len());
        for (line, placed) in lines.seq_lines().iter().zip(region.seq_lines()) {
            assert_eq!(
                (line.stride, line.room, line.count),
                (placed.stride, placed.room, placed.count),
                "one description for both forms"
            );
        }
        // SAFETY: the lines are the lent requesters' own description, read and not written.
        let laid = unsafe {
            crate::bounded::assert_lent_as_described(
                core::ptr::NonNull::from(&requesters).cast::<u8>(),
                core::mem::size_of::<LentRequesters>(),
                lines.seq_lines(),
                &rows.counts(),
            )
        };
        assert_eq!(laid, bytes);
    }
}

impl<R: ReplySink, G: ReplySink> Requesters<R, G, Lent> {
    /// The description of requesters of the lent policy, the region's of the same registries: the
    /// lines [`Self::lent`] lends and [`Self::arena_bytes`] counts, from the requesters' start.
    const LINES: crate::bounded::RegionLines<REQUESTER_LINES> = Self::places(0, 0);

    /// No query pending, each registry's rows lent from `arena` as `rows` states, in the order of
    /// their description ([`Requesters::places`]), the keyexpr each query was asked under kept in
    /// `keys`, the session's key arena, and held to `limits` as [`Requesters::with_limits`] holds
    /// one. Refused when the arena has not the room, the rows lent so far going back with the arena.
    pub fn lent(
        arena: &mut Arena,
        keys: KeySpace,
        rows: RequesterRows,
        limits: &crate::limits::SessionLimits,
    ) -> Result<Self, LendRefused> {
        let mut requesters = Self::default();
        let mut lend = crate::bounded::TableLender::new(arena);
        // SAFETY: the description is this type's: each line names a sequence of `requesters`, which
        // holds no value, and states the bytes of its rows (`SeqPlace::of`), and its key line the
        // queries' handle, which holds no key; `requesters` is reached by nothing else during the
        // call, and `keys` is the session's, which outlives them.
        unsafe {
            crate::key_arena::lend_region(
                core::ptr::NonNull::from(&mut requesters).cast::<u8>(),
                keys,
                &Self::LINES,
                &rows.counts(),
                &mut lend,
            );
        }
        lend.finish()?;
        requesters.limit_to(limits);
        Ok(requesters)
    }

    /// The bytes of an arena [`Self::lent`] takes for `rows`: its description's lines summed.
    /// `None` past the address space.
    pub const fn arena_bytes(rows: RequesterRows) -> Option<usize> {
        crate::bounded::seq_bytes(Self::LINES.seq_lines(), &rows.counts())
    }
}

#[cfg(feature = "alloc")]
impl<R: ReplySink, G: ReplySink> Requesters<R, G, crate::bounded::OnUse> {
    /// No query pending, each registry of at most the rows `rows` states, under the build's bound,
    /// taken at its first entry, the keyexpr each query was asked under counted against `keys`,
    /// the session's key budget, and held to `limits` as [`Requesters::with_limits`] holds one.
    /// Nothing is taken, so nothing is refused here: a get past a registry's count, or one the
    /// allocator or the budget has no room for, is refused when it is held.
    pub fn counted(
        keys: crate::on_use::BudgetKeys,
        rows: RequesterRows,
        limits: &crate::limits::SessionLimits,
    ) -> Self {
        let mut requesters = Self {
            replies: ReplyRegistry::counted(keys, rows.queries),
            #[cfg(feature = "liveliness-get")]
            liveliness_gets: LivelinessGetRegistry::counted(rows.liveliness_gets),
            #[cfg(not(feature = "liveliness-get"))]
            _gets: core::marker::PhantomData,
        };
        requesters.limit_to(limits);
        requesters
    }
}

impl<R: ReplySink, G: ReplySink, P: Storage> Requesters<R, G, P> {
    /// Hold each registry to the limits `limits` states: what the creator of the session resolved
    /// for it. What each registry holds is kept, and what it is asked for next is held to the new
    /// quota.
    pub fn limit_to(&mut self, limits: &crate::limits::SessionLimits) {
        self.replies.limit_to(limits.max_pending_queries_held());
        self.replies.limit_keys_to(limits.max_keyexpr_bytes_held());
        #[cfg(feature = "liveliness-get")]
        self.liveliness_gets
            .limit_to(limits.max_pending_liveliness_gets_held());
    }

    /// Drop every pending get of both registries without firing anything, keeping their rows: the
    /// requesters of a face that went, emptied for the next.
    pub fn clear(&mut self) {
        self.replies.clear();
        #[cfg(feature = "liveliness-get")]
        self.liveliness_gets.clear();
    }
}

impl<R: ReplySink, G: ReplySink, P: Storage> Default for Requesters<R, G, P> {
    /// No query pending. Of the lent policy, a requester lent no rows, which refuses every get.
    fn default() -> Self {
        Self {
            replies: ReplyRegistry::default(),
            #[cfg(feature = "liveliness-get")]
            liveliness_gets: LivelinessGetRegistry::default(),
            #[cfg(not(feature = "liveliness-get"))]
            _gets: core::marker::PhantomData,
        }
    }
}

/// The requester side of one session as the observer's fan and drains read it: the pending gets
/// and liveliness snapshots of [`Requesters`], or none at all ([`NoRequesters`]) in a build that
/// asks nothing, whose fan and drains then carry no requester path. Who holds the session's
/// requesters chooses which by the type it passes.
pub trait RequesterTables {
    /// Whether the liveliness token answering `interest_id` belongs to one of this session's
    /// pending liveliness snapshots, and so to no liveliness subscriber.
    #[cfg(feature = "liveliness-get")]
    fn claims(&self, interest_id: u64) -> bool;

    /// Fan `event` into the pending snapshots, then the pending gets, resolving the peer's keys
    /// through `peer_table`.
    #[cfg(any(
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-get"
    ))]
    fn dispatch_iteration_event<T: Storage, O: Storage>(
        &mut self,
        event: IterationEvent<'_, '_>,
        peer_table: crate::wireexpr_resolve::MappingSpaces<'_, T, O>,
    );

    /// [`Self::dispatch_iteration_event`] to the Finals alone, for a caller that handed each answer
    /// of a frame the copying receive decoded to the pending gets and snapshots itself, in their
    /// order, before this (`ReplyReceive::take_response`, `LivelinessGetRegistry::claim_token`):
    /// each Final then ends its get after every answer the frame carried.
    #[cfg(any(
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-get"
    ))]
    fn dispatch_finals_of(&mut self, event: IterationEvent<'_, '_>);

    /// [`Self::dispatch_iteration_event`] for one record lent where its frame lies, which a
    /// dispatch that tells the record's kind hands here for a Declare, a Response or a
    /// ResponseFinal alone. A requester side that holds no pending get takes nothing of it.
    #[cfg(any(
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-get"
    ))]
    fn dispatch_record<T: Storage, O: Storage>(
        &mut self,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_table: crate::wireexpr_resolve::MappingSpaces<'_, T, O>,
    ) {
        let _ = (record, peer_table);
    }

    /// Whether a snapshot terminated since the last drain, its prune still to run.
    #[cfg(feature = "liveliness-get")]
    fn has_finalized(&self) -> bool;

    /// Hand the interest of every snapshot that terminated to `sink` to prune.
    #[cfg(feature = "liveliness-get")]
    fn drain_prunes<S: LivelinessGetPrune>(&mut self, sink: &S);
}

impl<R: ReplySink, G: ReplySink, P: Storage> RequesterTables for Requesters<R, G, P> {
    #[cfg(feature = "liveliness-get")]
    fn claims(&self, interest_id: u64) -> bool {
        self.liveliness_gets.has_pending(interest_id)
    }

    #[cfg(any(
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-get"
    ))]
    fn dispatch_iteration_event<T: Storage, O: Storage>(
        &mut self,
        event: IterationEvent<'_, '_>,
        peer_table: crate::wireexpr_resolve::MappingSpaces<'_, T, O>,
    ) {
        #[cfg(feature = "liveliness-get")]
        self.liveliness_gets
            .dispatch_iteration_event(event, peer_table);
        #[cfg(any(feature = "codec-response", feature = "codec-response-final"))]
        self.replies.dispatch_iteration_event(event, peer_table);
    }

    #[cfg(any(
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-get"
    ))]
    fn dispatch_finals_of(&mut self, event: IterationEvent<'_, '_>) {
        #[cfg(feature = "liveliness-get")]
        self.liveliness_gets.dispatch_finals_of(event);
        #[cfg(any(feature = "codec-response", feature = "codec-response-final"))]
        self.replies.dispatch_finals_of(event);
    }

    #[cfg(any(
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-get"
    ))]
    fn dispatch_record<T: Storage, O: Storage>(
        &mut self,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        peer_table: crate::wireexpr_resolve::MappingSpaces<'_, T, O>,
    ) {
        #[cfg(all(feature = "liveliness-get", feature = "codec-declare"))]
        self.liveliness_gets.dispatch_record(record, peer_table);
        #[cfg(any(
            feature = "codec-response",
            all(feature = "codec-frame", feature = "codec-response-final")
        ))]
        self.replies.dispatch_record(record, peer_table);
        // Read by the tables the build reads a lent reply or snapshot into.
        let _ = (record, peer_table);
    }

    #[cfg(feature = "liveliness-get")]
    fn has_finalized(&self) -> bool {
        self.liveliness_gets.has_finalized()
    }

    #[cfg(feature = "liveliness-get")]
    fn drain_prunes<S: LivelinessGetPrune>(&mut self, sink: &S) {
        for interest_id in self.liveliness_gets.take_finalized() {
            sink.prune_liveliness_get_interest(interest_id);
        }
    }
}

/// The requester side of a session that asks nothing: no get and no liveliness snapshot is ever
/// pending, so the observer's fan hands it nothing and its drains find nothing in it. Of no size
/// and with nothing to drop: a session that holds it holds no table of pending gets.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NoRequesters;

impl RequesterTables for NoRequesters {
    #[cfg(feature = "liveliness-get")]
    fn claims(&self, _interest_id: u64) -> bool {
        false
    }

    #[cfg(any(
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-get"
    ))]
    fn dispatch_iteration_event<T: Storage, O: Storage>(
        &mut self,
        _event: IterationEvent<'_, '_>,
        _peer_table: crate::wireexpr_resolve::MappingSpaces<'_, T, O>,
    ) {
    }

    #[cfg(any(
        feature = "codec-response",
        feature = "codec-response-final",
        feature = "liveliness-get"
    ))]
    fn dispatch_finals_of(&mut self, _event: IterationEvent<'_, '_>) {}

    #[cfg(feature = "liveliness-get")]
    fn has_finalized(&self) -> bool {
        false
    }

    #[cfg(feature = "liveliness-get")]
    fn drain_prunes<S: LivelinessGetPrune>(&mut self, _sink: &S) {}
}

/// The calls a table of pending gets answers where a session keeps one ([`Requesters::lent`],
/// [`Requesters::arena_bytes`], [`Requesters::clear`]), answered for a session that asks nothing,
/// so the session's code that lends, sizes and empties its requester side is the same for both.
impl NoRequesters {
    /// No requester side to lend: nothing of `arena` is taken, whatever the rows say.
    pub fn lent(
        _arena: &mut Arena,
        _keys: KeySpace,
        _rows: RequesterRows,
        _limits: &crate::limits::SessionLimits,
    ) -> Result<Self, LendRefused> {
        Ok(Self)
    }

    /// The bytes of an arena [`Self::lent`] takes: none.
    pub const fn arena_bytes(_rows: RequesterRows) -> Option<usize> {
        Some(0)
    }

    /// No requester side to count: nothing is held, whatever the rows say.
    #[cfg(feature = "alloc")]
    pub fn counted(
        _keys: crate::on_use::BudgetKeys,
        _rows: RequesterRows,
        _limits: &crate::limits::SessionLimits,
    ) -> Self {
        Self
    }

    /// Nothing is pending, so nothing ends.
    pub fn clear(&mut self) {}
}

/// What the OTHER faces of a session declare, which the matching verdicts of one face's dispatch
/// count beside that face's own and the application's: a matching listener on a publisher
/// matches while ANY face's peer holds a subscriber for it, so a peer that undeclares one
/// leaves the listener matching while another still holds its own. A session with one face has
/// no other ([`NoOtherPeers`]).
pub trait OtherPeers {
    /// Whether another face's peer declared a subscriber the publisher `criterion` reaches.
    #[cfg(feature = "declare-subscriber")]
    fn subscribes(&self, criterion: &crate::declare::subscriber::PublisherCriterion) -> bool;

    /// Whether another face's peer declared a queryable the querier `criterion` reaches. `false`
    /// unless the faces say otherwise: a session whose engine reads no queryable a peer declares
    /// (an engine built without a querier or a queryable, in a build that has the plane for another
    /// crate's sake) has no other face that answers.
    #[cfg(feature = "declare-queryable")]
    fn answers(&self, criterion: &crate::declare::queryable::QuerierCriterion) -> bool {
        let _ = criterion;
        false
    }
}

/// The session has no face but the one dispatched.
pub struct NoOtherPeers;

impl OtherPeers for NoOtherPeers {
    #[cfg(feature = "declare-subscriber")]
    fn subscribes(&self, _criterion: &crate::declare::subscriber::PublisherCriterion) -> bool {
        false
    }

    #[cfg(feature = "declare-queryable")]
    fn answers(&self, _criterion: &crate::declare::queryable::QuerierCriterion) -> bool {
        false
    }
}

/// What the caller of a dispatch of an event took of its records itself, ahead of the dispatch and
/// in their order: each part then left alone by its plane. A caller that took nothing names the
/// default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TakenAhead {
    /// Every peer's query, handed to the queryables and owed its Final by the caller
    /// (`QueryPeer::pin_request`).
    pub queries: bool,
    /// Every peer token, bound or unbound in the peer's table and handed to the liveliness
    /// subscribers by the caller (`PeerTokens::take_token_view`): the plane keeps only the marks
    /// that end the subscribers' histories.
    pub tokens: bool,
    /// Every `Declare` of an owned frame, dispatched to the planes that tell what a peer declares
    /// one message at a time by the caller (`SlotObserverOf::dispatch_declare_message`), so a
    /// room the caller hands out after each message holds no more than one message makes.
    pub declares: bool,
}

/// Whether `event` is a frame of owned records, whose Declares a caller may take one message at a
/// time (`TakenAhead::declares`); a record lent where its frame lies is one message already.
fn owned_frame(event: IterationEvent<'_, '_>) -> bool {
    #[cfg(feature = "alloc")]
    {
        matches!(
            event,
            IterationEvent::Poll(crate::driver_loop::DriverLoopOutcome::FramePayload { .. })
        )
    }
    #[cfg(not(feature = "alloc"))]
    {
        let _ = event;
        false
    }
}

/// [`TakenAhead`] with what the entry point itself says of the answers to the pending gets and
/// snapshots, taken ahead by a caller of the planes beside the subscribers.
#[derive(Clone, Copy)]
struct Taken {
    replies: bool,
    ahead: TakenAhead,
}

/// What the application registered, shared by every session of the process. See
/// the module documentation. The sinks it registers are the types `K` names
/// ([`ObserverSinks`]): `SlotObserver` is the heap profile's, with boxed closures.
///
/// `P` is the storage of the tables the application writes (its subscriptions,
/// queryables, tokens and liveliness subscribers): the build's [`Profile`], or
/// [`Lent`] for an observer whose rows a session's arena lent at its open
/// ([`SlotObserverOf::lent`]), the declaration watchers' lists among them. What a peer
/// writes is in the [`PeerTables`] each call is handed, of their own policy.
///
/// `M` is what a matching listener's flips are handed to ([`MatchingReport`]): a boxed closure
/// unless the holder names a sink of its own.
pub struct SlotObserverOf<
    K: ObserverSinks = DefaultSinks,
    P: Storage = Profile,
    M: MatchingReport = DefaultMatchingReport,
> {
    /// The application's tables `K` keeps (`ObserverSinks::Tables`): the local subscriptions and
    /// queryables, in the registries of the storage policies ([`RegistryTables`]) or the
    /// session's one table set. One registration serves every session.
    pub tables: K::Tables<P>,
    /// The statechart switchboard (the keyexpr -> event table).
    #[cfg(all(feature = "alloc", feature = "switchboard"))]
    pub switchboard: SwitchboardRegistry,
    /// The application's listeners on the subscribers a peer declares.
    #[cfg(feature = "declare-subscriber")]
    pub remote_subscribers: RemoteSubscriberTable<K::Declared, K::Undeclared, P, M>,
    /// The application's listeners on the queryables a peer declares.
    #[cfg(feature = "declare-queryable")]
    pub remote_queryables: RemoteQueryableTable<K::Declared, K::Undeclared, P, M>,
    /// The matching sink type of a build that holds neither remote table, and so no listener.
    #[cfg(not(any(feature = "declare-subscriber", feature = "declare-queryable")))]
    matching: core::marker::PhantomData<M>,
    /// The application's listeners on the tokens a peer declares.
    #[cfg(feature = "liveliness-token")]
    pub liveliness: LivelinessRegistry<K::Declared, K::Undeclared, P>,
    /// The faces' peers holding a token on each key, for a half several faces share.
    #[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
    pub(crate) token_holders: TokenHolders,
}

/// The faces' peers holding a token on each key, counted by a half several faces share, by the link
/// of the face that holds it: a token on a key is present while any of them holds one, as zenoh's
/// is, so a row is told the key's `Put` at its first holder among the faces its links admit and
/// its `Delete` at the last. Each face's tables still keep their own tokens, which its link's loss
/// retracts alone.
#[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
pub(crate) struct TokenHolders {
    /// Each key held, with how many tokens on it the faces of each link hold; a key no face holds
    /// any more is taken out, and so is a link that holds none on it.
    held: alloc::collections::BTreeMap<
        alloc::string::String,
        alloc::vec::Vec<(crate::link_restriction::FaceLink, u32)>,
    >,
}

#[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
impl TokenHolders {
    const fn new() -> Self {
        Self {
            held: alloc::collections::BTreeMap::new(),
        }
    }

    /// Count what a token's news from the face of `face` does to the holders of `keyexpr`:
    /// whether the count saw the holder the news changes, `false` only for a holder lost that it
    /// never counted bound.
    fn count(
        &mut self,
        keyexpr: &str,
        face: crate::link_restriction::FaceLink,
        holding: crate::declare::liveliness_subscriber::Holding,
    ) -> bool {
        use crate::declare::liveliness_subscriber::Holding;
        match holding {
            Holding::Gained => {
                if !self.held.contains_key(keyexpr) {
                    self.held.insert(keyexpr.into(), alloc::vec::Vec::new());
                }
                let Some(faces) = self.held.get_mut(keyexpr) else {
                    return true;
                };
                match faces.iter_mut().find(|(link, _)| *link == face) {
                    Some((_, holders)) => *holders = holders.saturating_add(1),
                    None => faces.push((face, 1)),
                }
                true
            }
            Holding::Lost => {
                let Some(faces) = self.held.get_mut(keyexpr) else {
                    return false;
                };
                let Some((_, holders)) = faces.iter_mut().find(|(link, _)| *link == face) else {
                    return false;
                };
                *holders = holders.saturating_sub(1);
                faces.retain(|(_, holders)| *holders > 0);
                if faces.is_empty() {
                    self.held.remove(keyexpr);
                }
                true
            }
            Holding::Unheld => true,
        }
    }

    /// How many tokens on `keyexpr` the faces `links` admits hold.
    fn held_through(&self, keyexpr: &str, links: crate::link_restriction::RowLinks) -> u32 {
        self.held.get(keyexpr).map_or(0, |faces| {
            faces
                .iter()
                .filter(|(link, _)| links.admits(*link))
                .fold(0u32, |sum, (_, holders)| sum.saturating_add(*holders))
        })
    }

    /// Whether a row of `links` is told a token's news on `keyexpr` from the face of `face`,
    /// which changed the key's holders as `holding` says and was counted already (`seen`, as
    /// [`Self::count`] answered): only through a face the row admits, a `Put` when the news made
    /// the first holder among the faces the row admits, a `Delete` when none of them holds the key
    /// after it. A holder lost that the count never saw is told as one peer's table tells it.
    fn tells(
        &self,
        keyexpr: &str,
        face: crate::link_restriction::FaceLink,
        holding: crate::declare::liveliness_subscriber::Holding,
        seen: bool,
        links: crate::link_restriction::RowLinks,
    ) -> bool {
        use crate::declare::liveliness_subscriber::Holding;
        if !links.admits(face) {
            return false;
        }
        if !seen {
            return true;
        }
        match holding {
            Holding::Gained => self.held_through(keyexpr, links) == 1,
            Holding::Lost | Holding::Unheld => self.held_through(keyexpr, links) == 0,
        }
    }
}

/// The keys some face's peer holds a token on, read from the half the faces share: what a history
/// subscriber registered in the half is replayed, whichever face holds each key. Keys and not
/// tokens: a face's token id names a token only on the link it came over, and a key several faces
/// hold is one token present to the subscribers (`TokenHolders`).
#[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
#[derive(Clone, Copy)]
pub struct TokenPresence<'a> {
    holders: &'a TokenHolders,
}

#[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
impl<'a> TokenPresence<'a> {
    pub(crate) const fn of(holders: &'a TokenHolders) -> Self {
        Self { holders }
    }

    /// The keys held, in their order.
    pub fn keys(self) -> impl Iterator<Item = &'a str> {
        self.holders.held.keys().map(alloc::string::String::as_str)
    }

    /// Tell subscriber `interest_id` of `subs` a `Put` of each held key its pattern meets and some
    /// face its links admit holds, in key order, through `cx`: how many. Each sample's `token_id`
    /// is `0`, as no one face's id names a key that several faces may hold.
    pub fn replay_to<L, X>(self, subs: &mut L, cx: &mut X, interest_id: u64) -> usize
    where
        L: crate::declare::liveliness_subscriber::LocalLivelinessSubscribers,
        L::Sink: crate::declare::liveliness_subscriber::LivelinessDelivered<X, L::RowId>,
    {
        use crate::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
        use crate::declare::liveliness_subscriber::LivelinessDelivered;
        let mut told = 0usize;
        let links = subs.links_of(interest_id);
        for key in self.keys() {
            let Some(pattern) = subs.pattern_of(interest_id) else {
                break;
            };
            if !crate::keyexpr_match::keyexpr_intersects(pattern, key)
                || self.holders.held_through(key, links) == 0
            {
                continue;
            }
            let Some((id, row)) = subs.row_of(interest_id) else {
                break;
            };
            L::Sink::tell(
                cx,
                id,
                row,
                LivelinessSample {
                    kind: LivelinessSampleKind::Put,
                    keyexpr: key,
                    token_id: 0,
                },
            );
            told = told.saturating_add(1);
        }
        told
    }
}

/// The session's liveliness subscribers as a half several faces share tells them a peer's
/// tokens: through its count of each key's holders.
#[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
struct CountedSubscribers<'a, L> {
    subs: &'a mut L,
    holders: &'a mut TokenHolders,
}

#[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
impl<L: crate::declare::liveliness_subscriber::LocalLivelinessSubscribers>
    crate::declare::liveliness_subscriber::LocalLivelinessSubscribers
    for CountedSubscribers<'_, L>
{
    type Sink = L::Sink;
    type RowId = L::RowId;

    fn fire_matching<A, D>(
        &mut self,
        keyexpr: &str,
        historical: bool,
        admits: A,
        deliver: D,
    ) -> usize
    where
        A: FnMut(crate::link_restriction::RowLinks) -> bool,
        D: FnMut(Self::RowId, crate::sink::RowAccess<'_, Self::Sink>),
    {
        self.subs
            .fire_matching(keyexpr, historical, admits, deliver)
    }

    fn pattern_of(&self, interest_id: u64) -> Option<&str> {
        self.subs.pattern_of(interest_id)
    }

    fn links_of(&self, interest_id: u64) -> crate::link_restriction::RowLinks {
        self.subs.links_of(interest_id)
    }

    fn fire_news<D>(
        &mut self,
        keyexpr: &str,
        holding: crate::declare::liveliness_subscriber::Holding,
        from: crate::declare::liveliness_subscriber::NewsFrom,
        deliver: D,
    ) -> usize
    where
        D: FnMut(Self::RowId, crate::sink::RowAccess<'_, Self::Sink>),
    {
        let seen = self.holders.count(keyexpr, from.face, holding);
        let holders = &*self.holders;
        let face = from.face;
        let admits = move |links: crate::link_restriction::RowLinks| {
            holders.tells(keyexpr, face, holding, seen, links)
        };
        self.subs
            .fire_matching(keyexpr, from.historical, admits, deliver)
    }

    fn row_of(
        &mut self,
        interest_id: u64,
    ) -> Option<(Self::RowId, crate::sink::RowAccess<'_, Self::Sink>)> {
        self.subs.row_of(interest_id)
    }

    fn mark_history_complete(&mut self, interest_id: u64) {
        self.subs.mark_history_complete(interest_id);
    }
}

/// The sink types a node registers on its [`SlotObserverOf`]: one type for each kind of
/// registration, which is what lets the observer name no heap type. The heap profile's
/// (`HeapSinks`) are the boxed closures; a node with no allocator names closed types
/// of its own (a function pointer and a `&'static` context, an enum over the few
/// registrations it makes).
pub trait ObserverSinks {
    /// What a local subscription's row keeps of its subscriber, delivered through
    /// [`Self::Delivery`].
    type Subscriber;
    /// The id the tables give a subscription's row, which a delivery names it by.
    type SubscriberId: Copy;
    /// The id the tables give a queryable's row, which a delivery names it by.
    type QueryableId: Copy;
    /// The id the tables give a liveliness subscriber's row, which a delivery names it by.
    type LivelinessSubscriberId: Copy;
    /// The context a matched row is delivered through, handed to the dispatch
    /// ([`SlotObserverOf::dispatch_event`]) so a row holds no reference to the state its samples,
    /// its queries and its tokens go to. `()` for rows that deliver themselves ([`SampleSink`],
    /// `crate::query::ResponderSink`, [`LivelinessSampleSink`]). How each kind's rows are told
    /// through it is the rows' own: [`Self::Queryable`], [`Self::LivelinessSubscriber`]; a
    /// subscriber's sample is handed to it ([`SampleDelivery`]) only by a dispatch that hands the
    /// samples out through it, so a caller that hands each sample out itself
    /// (`SlotObserverOf::dispatch_record_but_samples`) names a context that takes none.
    type Delivery;
    /// The application's tables, of storage `P`, as one bundle: the registries of the storage
    /// policies ([`RegistryTables`]), or the session's one table set, whose rows are the session's
    /// only record of each entity. One type for every kind the bundle holds, so a kind that moves
    /// into it adds no type here (`docs/c-abi-architecture.md`, P1).
    type Tables<P: Storage>: ObserverTables<Sink = Self::Subscriber, RowId = Self::SubscriberId>
        + QueryTables<Self::Queryable, Self::QueryableId>
        + LivelinessTables<Self::LivelinessSubscriber, Self::LivelinessSubscriberId>;
    /// What a local queryable's row keeps of its queryable, asked through [`Self::Delivery`]: a
    /// row that answers itself is asked by `()` with the view and the responder of the wire
    /// dispatch as their own types, so a closed sink is called with no vtable.
    #[cfg(feature = "query-queryable")]
    type Queryable: QueryDelivered<Self::Delivery, Self::QueryableId>;
    /// What a local queryable's row keeps of its queryable; a build that asks none reads nothing
    /// of it.
    #[cfg(not(feature = "query-queryable"))]
    type Queryable;
    /// What a local liveliness subscriber's row keeps of its subscriber, told through
    /// [`Self::Delivery`].
    type LivelinessSubscriber: LivelinessDelivered<Self::Delivery, Self::LivelinessSubscriberId>;
    /// What a peer's declaration is announced to.
    type Declared: DeclSink;
    /// What a peer's undeclaration is announced to.
    type Undeclared: UndeclSink;
}

/// The heap profile's registrations: boxed closures.
#[cfg(feature = "alloc")]
pub struct HeapSinks;

#[cfg(feature = "alloc")]
impl ObserverSinks for HeapSinks {
    type Subscriber = crate::sink::BoxedSink;
    type SubscriberId = SubscriptionId;
    type QueryableId = crate::query::QueryableId;
    type LivelinessSubscriberId = u64;
    type Delivery = ();
    type Tables<P: Storage> =
        RegistryTables<Self::Subscriber, Self::Queryable, Self::LivelinessSubscriber, P>;
    type Queryable = crate::query_sink::BoxedQuerySink;
    type LivelinessSubscriber = crate::declare::liveliness_sample::BoxedLivelinessSampleSink;
    type Declared = crate::decl_sink::BoxedDeclSink;
    type Undeclared = crate::decl_sink::BoxedUndeclSink;
}

/// A registration that cannot exist: a type with no values, for the kinds of
/// registration a node makes none of. It stands in for them in [`NoSinks`], so a build
/// with no allocator has a default observer type to name that registers nothing.
#[derive(Debug, Clone, Copy)]
pub enum NoSink {}

impl SampleSink for NoSink {
    fn deliver(&mut self, _sample: &dyn crate::sink::SampleView) {
        match *self {}
    }
}

impl QuerySink for NoSink {
    fn handle(
        &mut self,
        _query: &dyn crate::query_sink::QueryView,
        _out: &mut dyn crate::query_sink::ReplyOut,
    ) {
        match *self {}
    }
}

impl DeclSink for NoSink {
    fn on_declared(&mut self, _decl: &dyn crate::decl_sink::DeclView) {
        match *self {}
    }
}

impl UndeclSink for NoSink {
    fn on_undeclared(&mut self, _id: u64) {
        match *self {}
    }
}

impl LivelinessSampleSink for NoSink {
    fn on_sample(&mut self, _sample: crate::declare::liveliness_sample::LivelinessSample<'_>) {
        match *self {}
    }
}

/// What the observer asks of the application's tables ([`ObserverSinks::Tables`]) beyond what
/// its paths read of the subscriptions ([`LocalSubscribers`]): to be made empty and to be held to
/// the session's limits.
pub trait ObserverTables: LocalSubscribers + Sized {
    /// Write tables of no entity at `at`, one table at a time, so the tables are never a value of
    /// their own on a stack: the largest value this holds is one table. Of the lent policy they
    /// were lent no rows, and refuse every registration; [`LentTables::lend`] makes the ones a
    /// session holds.
    ///
    /// # Safety
    ///
    /// `at` must be aligned and valid for a write of `Self`. What it held is not dropped.
    unsafe fn init_empty_at(at: *mut Self);

    /// Hold the tables to the limits `limits` states, what the creator of the session resolved for
    /// them. What they hold is kept, and what they are asked for next is held to the new bound.
    fn hold_to(&mut self, limits: &crate::limits::SessionLimits);

    /// The session's own tokens, which these tables are the one holder of: what a peer's
    /// liveliness Interest is answered from, and what a staged answer reads its key from at the
    /// drain.
    #[cfg(feature = "liveliness-token")]
    fn held_tokens(&self) -> &dyn crate::declare::local_token::HeldTokens;
}

/// The table of the application's tables the session's own queryables are kept in and asked
/// through, whose rows keep a `Sink` named by an `Id`. Without `query-queryable` the build keeps
/// none, and every bundle meets this with nothing.
pub trait QueryTables<Sink, Id> {
    /// The queryables' table.
    #[cfg(feature = "query-queryable")]
    type Queryables: LocalQueryables<Sink = Sink, RowId = Id>;

    /// The storage policy of the table of the key expressions the session declared, which
    /// [`Self::queries_mut`] lends as our own id space.
    #[cfg(feature = "query-queryable")]
    type QueryOwnPolicy: Storage;

    /// The queryables, to read: none of them where the tables keep none.
    #[cfg(feature = "query-queryable")]
    fn queryables(&self) -> &Self::Queryables;

    /// The queryables to ask, with our own id space beside them where the tables hold the key
    /// expressions the session declared: a peer's query names its key through the one while the
    /// other is asked, so the two are borrowed apart. Tables that keep no queryable hand queryables
    /// of which none is reached, so a peer's query is ended as one no queryable answers.
    #[cfg(feature = "query-queryable")]
    fn queries_mut(
        &mut self,
    ) -> (
        Option<crate::wireexpr_resolve::OwnSpace<'_, Self::QueryOwnPolicy>>,
        &mut Self::Queryables,
    );
}

/// The table of the application's tables the session's own liveliness subscribers are kept in and
/// told a peer's tokens through, whose rows keep a `Sink` named by an `Id`. Without
/// `liveliness-subscriber` the build keeps none, and every bundle meets this with nothing.
pub trait LivelinessTables<Sink, Id> {
    /// The liveliness subscribers' table.
    #[cfg(feature = "liveliness-subscriber")]
    type LivelinessSubscribers: LocalLivelinessSubscribers<Sink = Sink, RowId = Id>;

    /// The storage policy of the table of the key expressions the session declared, which
    /// [`Self::liveliness_mut`] lends as our own id space.
    #[cfg(feature = "liveliness-subscriber")]
    type LivelinessOwnPolicy: Storage;

    /// The liveliness subscribers, to read, where the tables keep them.
    #[cfg(feature = "liveliness-subscriber")]
    fn liveliness_subscribers(&self) -> Option<&Self::LivelinessSubscribers>;

    /// The liveliness subscribers to tell where the tables keep them, with our own id space beside
    /// them where the tables hold the key expressions the session declared: a peer's token names
    /// its key through the one while the other is told, so the two are borrowed apart.
    #[cfg(feature = "liveliness-subscriber")]
    fn liveliness_mut(
        &mut self,
    ) -> (
        Option<crate::wireexpr_resolve::OwnSpace<'_, Self::LivelinessOwnPolicy>>,
        Option<&mut Self::LivelinessSubscribers>,
    );
}

/// An [`ObserverTables`] whose rows a session's arena lends at its open
/// ([`SlotObserverOf::lent`]).
pub trait LentTables: ObserverTables {
    /// What the tables are lent by: how many rows of each kind.
    type Rows;

    /// Tables of no entity, their rows lent from `arena` as `rows` states, their keys kept in
    /// `keys`, the session's key arena. Refused, the rows lent so far going back with the arena,
    /// when the arena has not the room or `rows` is past the build's bound.
    fn lend(arena: &mut Arena, keys: KeySpace, rows: Self::Rows) -> Result<Self, LendRefused>;
}

/// An [`ObserverTables`] of the on-use policy, made with the count of each table and no memory,
/// which each table takes at its first row ([`SlotObserverOf::counted`]).
#[cfg(feature = "alloc")]
pub trait CountedTables: ObserverTables {
    /// What the tables are counted by: how many rows of each kind.
    type Rows;

    /// Tables of no entity, each of at most the rows `rows` states, under the build's bound, their
    /// keys counted against `keys`, the session's key budget. Nothing is taken, so nothing is
    /// refused.
    fn counted(keys: crate::on_use::BudgetKeys, rows: Self::Rows) -> Self;
}

/// The application's tables of the storage policies: the subscriber table, the queryable registry,
/// the liveliness subscribers' table and the session's own tokens, each the record of its kind.
/// `S` is a subscription's sink, `Q` a queryable's, `L` a liveliness subscriber's.
pub struct RegistryTables<S, Q, L: LivelinessSampleSink, P: Storage = Profile> {
    /// The local subscriptions.
    pub subscribers: SubscriberTable<S, P>,
    /// The local queryables.
    #[cfg(feature = "query-queryable")]
    pub queryables: QueryableRegistry<Q, P>,
    #[cfg(not(feature = "query-queryable"))]
    queryables: core::marker::PhantomData<fn() -> Q>,
    /// The local liveliness subscribers.
    #[cfg(feature = "liveliness-subscriber")]
    pub liveliness_subscribers: LivelinessSubscriberTable<L, P>,
    #[cfg(not(feature = "liveliness-subscriber"))]
    liveliness_subscribers: core::marker::PhantomData<fn() -> L>,
    /// The tokens the session holds, which a peer's liveliness Interest is answered from.
    #[cfg(feature = "liveliness-token")]
    pub local_tokens: LocalTokenRegistry<P>,
}

/// How many rows each registry of [`RegistryTables`] of the lent policy is lent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegistryRows {
    /// The subscriptions (`MAX_SUBSCRIPTIONS`).
    pub subscribers: usize,
    /// The queryables (`MAX_QUERYABLES`).
    pub queryables: usize,
    /// The liveliness subscribers (`MAX_LIVELINESS_SUBSCRIPTIONS`).
    pub liveliness_subscribers: usize,
    /// The tokens the session holds (`MAX_LOCAL_TOKENS`).
    pub local_tokens: usize,
}

/// The subscriptions are the subscriber table's: every read is its own.
impl<S, Q, L: LivelinessSampleSink, P: Storage> LocalSubscribers for RegistryTables<S, Q, L, P> {
    type Sink = S;
    type RowId = SubscriptionId;
    type OwnPolicy = P;

    fn epoch(&self) -> u64 {
        LocalSubscribers::epoch(&self.subscribers)
    }

    fn next_subscription_id(&self) -> u64 {
        LocalSubscribers::next_subscription_id(&self.subscribers)
    }

    fn for_each_subscription(
        &self,
        to: crate::link_restriction::FaceLink,
        f: &mut dyn FnMut(u64, &str, crate::locality::Locality),
    ) {
        LocalSubscribers::for_each_subscription(&self.subscribers, to, f);
    }

    fn any_subscription(
        &self,
        to: crate::link_restriction::FaceLink,
        f: &mut dyn FnMut(u64, &str, crate::locality::Locality) -> bool,
    ) -> bool {
        LocalSubscribers::any_subscription(&self.subscribers, to, f)
    }

    fn pattern_of(&self, id: u64) -> Option<&str> {
        LocalSubscribers::pattern_of(&self.subscribers, id)
    }

    fn next_entity_id(&self) -> Option<u32> {
        LocalSubscribers::next_entity_id(&self.subscribers)
    }

    fn consume_entity_id(&mut self) {
        LocalSubscribers::consume_entity_id(&mut self.subscribers);
    }

    fn has_local_matching(&self, key: &str) -> bool {
        LocalSubscribers::has_local_matching(&self.subscribers, key)
    }

    #[cfg(feature = "shared-application-half")]
    fn has_local_matching_any_origin(&self, key: &str) -> bool {
        LocalSubscribers::has_local_matching_any_origin(&self.subscribers, key)
    }

    fn fire_matching<D: FnMut(SubscriptionId, crate::sink::RowAccess<'_, S>)>(
        &mut self,
        key: &str,
        local: bool,
        repeats_previous: bool,
        deliver: D,
    ) -> usize {
        LocalSubscribers::fire_matching(
            &mut self.subscribers,
            key,
            local,
            repeats_previous,
            deliver,
        )
    }

    fn deliver_from_peer<D: FnMut(SubscriptionId, crate::sink::RowAccess<'_, S>)>(
        &mut self,
        key: &str,
        class: Option<crate::key_gate::ClassId>,
        how: crate::pubsub::PeerDelivery,
        deliver: D,
    ) -> usize {
        LocalSubscribers::deliver_from_peer(&mut self.subscribers, key, class, how, deliver)
    }

    #[cfg(feature = "alloc")]
    fn end_plain_frame<X: SampleDelivery<S, SubscriptionId>>(&mut self, cx: &mut X) {
        LocalSubscribers::end_plain_frame(&mut self.subscribers, cx);
    }
}

impl<S, Q, L: LivelinessSampleSink, P: Storage> ObserverTables for RegistryTables<S, Q, L, P> {
    unsafe fn init_empty_at(at: *mut Self) {
        use core::ptr::{self, addr_of_mut};
        // A field added to the tables and not written below would be read uninitialised. This
        // names every field with no `..`, so adding one without naming it here (and so without
        // writing it below) does not compile.
        let _every_field_is_written = |tables: &Self| {
            let Self {
                subscribers: _,
                queryables: _,
                liveliness_subscribers: _,
                #[cfg(feature = "liveliness-token")]
                    local_tokens: _,
            } = tables;
        };
        // Each gated statement opens with the path `ptr::write(`, not with the `addr_of_mut!`
        // macro, as `SlotObserverOf::init_in_place` says why.
        // SAFETY: the caller's; each field the list above names is written once through a pointer
        // to it.
        unsafe {
            ptr::write(addr_of_mut!((*at).subscribers), SubscriberTable::default());
            #[cfg(feature = "query-queryable")]
            ptr::write(addr_of_mut!((*at).queryables), QueryableRegistry::default());
            #[cfg(not(feature = "query-queryable"))]
            ptr::write(addr_of_mut!((*at).queryables), core::marker::PhantomData);
            #[cfg(feature = "liveliness-subscriber")]
            ptr::write(
                addr_of_mut!((*at).liveliness_subscribers),
                LivelinessSubscriberTable::default(),
            );
            #[cfg(not(feature = "liveliness-subscriber"))]
            ptr::write(
                addr_of_mut!((*at).liveliness_subscribers),
                core::marker::PhantomData,
            );
            #[cfg(feature = "liveliness-token")]
            ptr::write(
                addr_of_mut!((*at).local_tokens),
                LocalTokenRegistry::default(),
            );
        }
    }

    #[cfg(feature = "liveliness-token")]
    fn held_tokens(&self) -> &dyn crate::declare::local_token::HeldTokens {
        &self.local_tokens
    }

    fn hold_to(&mut self, limits: &crate::limits::SessionLimits) {
        self.subscribers.limit_to(limits.max_subscriptions_held());
        self.subscribers.limit_memo_to(limits.match_memo_slots());
        self.subscribers
            .limit_keys_to(limits.max_keyexpr_bytes_held());
        #[cfg(feature = "query-queryable")]
        {
            self.queryables.limit_to(limits.max_queryables_held());
            self.queryables
                .limit_keys_to(limits.max_keyexpr_bytes_held());
        }
        #[cfg(feature = "liveliness-subscriber")]
        {
            self.liveliness_subscribers
                .limit_to(limits.max_liveliness_subscriptions_held());
            self.liveliness_subscribers
                .limit_keys_to(limits.max_keyexpr_bytes_held());
        }
        #[cfg(feature = "liveliness-token")]
        {
            self.local_tokens.limit_to(limits.max_local_tokens_held());
            self.local_tokens
                .limit_keys_to(limits.max_keyexpr_bytes_held());
        }
    }
}

impl<S, Q, L: LivelinessSampleSink, P: Storage> QueryTables<Q, crate::query::QueryableId>
    for RegistryTables<S, Q, L, P>
{
    #[cfg(feature = "query-queryable")]
    type Queryables = QueryableRegistry<Q, P>;
    #[cfg(feature = "query-queryable")]
    type QueryOwnPolicy = P;

    #[cfg(feature = "query-queryable")]
    fn queryables(&self) -> &QueryableRegistry<Q, P> {
        &self.queryables
    }

    #[cfg(feature = "query-queryable")]
    fn queries_mut(
        &mut self,
    ) -> (
        Option<crate::wireexpr_resolve::OwnSpace<'_, P>>,
        &mut QueryableRegistry<Q, P>,
    ) {
        (
            LocalSubscribers::own_space(&self.subscribers),
            &mut self.queryables,
        )
    }
}

/// The liveliness subscribers' slots are named by their Interest's id.
impl<S, Q, L: LivelinessSampleSink, P: Storage> LivelinessTables<L, u64>
    for RegistryTables<S, Q, L, P>
{
    #[cfg(feature = "liveliness-subscriber")]
    type LivelinessSubscribers = LivelinessSubscriberTable<L, P>;
    #[cfg(feature = "liveliness-subscriber")]
    type LivelinessOwnPolicy = P;

    #[cfg(feature = "liveliness-subscriber")]
    fn liveliness_subscribers(&self) -> Option<&LivelinessSubscriberTable<L, P>> {
        Some(&self.liveliness_subscribers)
    }

    #[cfg(feature = "liveliness-subscriber")]
    fn liveliness_mut(
        &mut self,
    ) -> (
        Option<crate::wireexpr_resolve::OwnSpace<'_, P>>,
        Option<&mut LivelinessSubscriberTable<L, P>>,
    ) {
        (
            LocalSubscribers::own_space(&self.subscribers),
            Some(&mut self.liveliness_subscribers),
        )
    }
}

impl<S, Q, L: LivelinessSampleSink> LentTables for RegistryTables<S, Q, L, Lent> {
    type Rows = RegistryRows;

    fn lend(arena: &mut Arena, keys: KeySpace, rows: RegistryRows) -> Result<Self, LendRefused> {
        Ok(Self {
            subscribers: SubscriberTable::lent(arena, keys, rows.subscribers)?,
            #[cfg(feature = "query-queryable")]
            queryables: QueryableRegistry::lent(arena, keys, rows.queryables)?,
            #[cfg(not(feature = "query-queryable"))]
            queryables: core::marker::PhantomData,
            #[cfg(feature = "liveliness-subscriber")]
            liveliness_subscribers: LivelinessSubscriberTable::lent(
                arena,
                keys,
                rows.liveliness_subscribers,
            )?,
            #[cfg(not(feature = "liveliness-subscriber"))]
            liveliness_subscribers: core::marker::PhantomData,
            #[cfg(feature = "liveliness-token")]
            local_tokens: LocalTokenRegistry::lent(arena, keys, rows.local_tokens)?,
        })
    }
}

/// The session's one table set keeps no quota of its own: each table's bound is the rows its
/// creator gave it ([`SessionTables::limit_to`], [`SessionTables::lent`]), and a key it cannot
/// keep is refused by the key arena. Of the session's limits it reads the match cache's size.
impl<F: RowCallbacks, P: Storage> ObserverTables for SessionTables<F, P> {
    unsafe fn init_empty_at(at: *mut Self) {
        // SAFETY: the caller's.
        unsafe { core::ptr::write(at, Self::new()) }
    }

    /// The rows of the tokens' table, none where the tables keep no tokens.
    #[cfg(feature = "liveliness-token")]
    fn held_tokens(&self) -> &dyn crate::declare::local_token::HeldTokens {
        self
    }

    fn hold_to(&mut self, limits: &crate::limits::SessionLimits) {
        self.limit_memo_to(limits.match_memo_slots());
    }
}

impl<F: RowCallbacks, P: Storage> QueryTables<F::Queryable, crate::session_tables::QueryableHandle>
    for SessionTables<F, P>
{
    // The queryables are rows of the one table of entities: tables that keep none hold no row of
    // their kind, so a query reaches none of them.
    #[cfg(feature = "query-queryable")]
    type Queryables = crate::session_tables::OwnQueryables<F, P>;
    #[cfg(feature = "query-queryable")]
    type QueryOwnPolicy = P;

    #[cfg(feature = "query-queryable")]
    fn queryables(&self) -> &Self::Queryables {
        SessionTables::queryables(self)
    }

    #[cfg(feature = "query-queryable")]
    fn queries_mut(
        &mut self,
    ) -> (
        Option<crate::wireexpr_resolve::OwnSpace<'_, P>>,
        &mut Self::Queryables,
    ) {
        let (own, queryables) = SessionTables::queries_mut(self);
        (Some(own), queryables)
    }
}

impl<F: RowCallbacks, P: Storage>
    LivelinessTables<F::LivelinessSubscriber, crate::session_tables::LivelinessSubscriberHandle>
    for SessionTables<F, P>
{
    #[cfg(feature = "liveliness-subscriber")]
    type LivelinessSubscribers = crate::session_tables::LivelinessSubscribers<F, P>;
    #[cfg(feature = "liveliness-subscriber")]
    type LivelinessOwnPolicy = P;

    // The liveliness subscribers are rows of the subscribers' one table: tables that keep none
    // hold no row of their kind, so a peer's token reaches none of them.
    #[cfg(feature = "liveliness-subscriber")]
    fn liveliness_subscribers(&self) -> Option<&Self::LivelinessSubscribers> {
        Some(SessionTables::liveliness_subscribers(self))
    }

    #[cfg(feature = "liveliness-subscriber")]
    fn liveliness_mut(
        &mut self,
    ) -> (
        Option<crate::wireexpr_resolve::OwnSpace<'_, P>>,
        Option<&mut Self::LivelinessSubscribers>,
    ) {
        let (own, subscribers) = SessionTables::liveliness_mut(self);
        (Some(own), Some(subscribers))
    }
}

impl<F: RowCallbacks> LentTables for SessionTables<F, Lent> {
    type Rows = TableRows;

    fn lend(arena: &mut Arena, keys: KeySpace, rows: TableRows) -> Result<Self, LendRefused> {
        Self::lent(arena, keys, &rows)
    }
}

#[cfg(feature = "alloc")]
impl<F: RowCallbacks> CountedTables for SessionTables<F, crate::bounded::OnUse> {
    type Rows = TableRows;

    fn counted(keys: crate::on_use::BudgetKeys, rows: TableRows) -> Self {
        SessionTables::<F, crate::bounded::OnUse>::counted(keys, &rows)
    }
}

/// The observer with no registration of any kind.
pub struct NoSinks;

impl ObserverSinks for NoSinks {
    type Subscriber = NoSink;
    type SubscriberId = SubscriptionId;
    type QueryableId = crate::query::QueryableId;
    type LivelinessSubscriberId = u64;
    type Delivery = ();
    type Tables<P: Storage> =
        RegistryTables<Self::Subscriber, Self::Queryable, Self::LivelinessSubscriber, P>;
    type Queryable = NoSink;
    type LivelinessSubscriber = NoSink;
    type Declared = NoSink;
    type Undeclared = NoSink;
}

/// The sinks an observer is typed with when nothing else is named: the heap profile's
/// where there is a heap, none where there is not.
#[cfg(feature = "alloc")]
pub type DefaultSinks = HeapSinks;
/// See the heap form.
#[cfg(not(feature = "alloc"))]
pub type DefaultSinks = NoSinks;

/// The observer of the heap profile, as it has always been named.
#[cfg(feature = "alloc")]
pub type SlotObserver = SlotObserverOf<HeapSinks>;

impl<K: ObserverSinks> Default for SlotObserverOf<K> {
    fn default() -> Self {
        Self::new()
    }
}

/// Where a cell stands: nothing in it, an observer nobody holds, or one a guard holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CellState {
    Empty,
    Idle,
    Held,
}

/// A second [`ObserverCell::init_with`] on a cell that already holds its observer.
#[derive(Debug, PartialEq, Eq)]
pub struct AlreadyInitialised;

/// The process-wide observer's place, for a `static`: empty until [`Self::init_with`]
/// builds the observer in it, once, and lent through [`Self::try_borrow_mut`] after that,
/// one holder at a time (the rule `RefCell` keeps, refused as a value on a second).
///
/// It exists for the observer's size. A `RefCell<SlotObserverOf>` can only be filled by
/// value, and the value passes through every call that hands it on: on a 32 KB stack the
/// four copies the install of the Zephyr node made came to 69 KB of the node's main
/// frame, and the node's own loop ran below its stack. Here the observer is written
/// field by field into the cell where it stays, and the callback that registers on it
/// holds a reference to it, never the value.
pub struct ObserverCell<K: ObserverSinks> {
    state: core::cell::Cell<CellState>,
    value: core::cell::UnsafeCell<MaybeUninit<SlotObserverOf<K>>>,
}

impl<K: ObserverSinks> ObserverCell<K> {
    /// An empty cell, for a `static`.
    pub const fn new() -> Self {
        Self {
            state: core::cell::Cell::new(CellState::Empty),
            value: core::cell::UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// Build the observer in the cell (nothing registered) and hand it to `register`,
    /// which holds it while it runs. The cell is `Held` meanwhile, so a `try_borrow_mut`
    /// from inside `register` lends nothing.
    ///
    /// # Errors
    ///
    /// [`AlreadyInitialised`] if the cell holds its observer already, which is then
    /// left as it was.
    pub fn init_with<R>(
        &self,
        register: impl FnOnce(&mut SlotObserverOf<K>) -> R,
    ) -> Result<R, AlreadyInitialised> {
        if self.state.get() != CellState::Empty {
            return Err(AlreadyInitialised);
        }
        self.state.set(CellState::Held);
        let at = self.value.get().cast::<SlotObserverOf<K>>();
        // SAFETY: the cell is empty, so nothing refers into it and nothing in it needs
        // dropping; `at` is the cell's own storage, aligned for the observer.
        unsafe { SlotObserverOf::init_in_place(at) };
        // SAFETY: just written; the cell is `Held`, so this is the only reference.
        let result = register(unsafe { &mut *at });
        self.state.set(CellState::Idle);
        Ok(result)
    }

    /// Whether the observer has been built.
    pub fn is_initialised(&self) -> bool {
        self.state.get() != CellState::Empty
    }

    /// Lend the observer, or `None` for a cell with no observer yet or one a guard
    /// holds: a dispatch reached from inside a dispatch, which the profile's one
    /// cooperative task never does, is refused rather than lent twice.
    pub fn try_borrow_mut(&self) -> Option<ObserverGuard<'_, K>> {
        if self.state.get() != CellState::Idle {
            return None;
        }
        self.state.set(CellState::Held);
        Some(ObserverGuard { cell: self })
    }
}

impl<K: ObserverSinks> Default for ObserverCell<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: ObserverSinks> Drop for ObserverCell<K> {
    fn drop(&mut self) {
        if self.state.get() != CellState::Empty {
            // SAFETY: a cell that is not empty holds an observer `init_with` built, and
            // `&mut self` means no guard is out.
            unsafe { self.value.get_mut().assume_init_drop() };
        }
    }
}

/// The observer, lent by an [`ObserverCell`] until the guard drops.
pub struct ObserverGuard<'a, K: ObserverSinks> {
    cell: &'a ObserverCell<K>,
}

impl<K: ObserverSinks> core::ops::Deref for ObserverGuard<'_, K> {
    type Target = SlotObserverOf<K>;

    fn deref(&self) -> &SlotObserverOf<K> {
        // SAFETY: a guard exists only for a built observer, and holds the cell `Held`.
        unsafe { (*self.cell.value.get()).assume_init_ref() }
    }
}

impl<K: ObserverSinks> core::ops::DerefMut for ObserverGuard<'_, K> {
    fn deref_mut(&mut self) -> &mut SlotObserverOf<K> {
        // SAFETY: as in `deref`, and the cell is `Held`, so this is the one reference.
        unsafe { (*self.cell.value.get()).assume_init_mut() }
    }
}

impl<K: ObserverSinks> Drop for ObserverGuard<'_, K> {
    fn drop(&mut self) {
        self.cell.state.set(CellState::Idle);
    }
}

impl<K: ObserverSinks> SlotObserverOf<K> {
    /// An observer with nothing registered.
    ///
    /// By value, so the whole observer (about 16 KB in the Zephyr node's image) is one
    /// more value on the caller's stack. A node whose stack is a few tens of KB places
    /// it with [`ObserverCell::init_with`] instead, which builds it where it stays.
    pub fn new() -> Self {
        let mut observer = MaybeUninit::<Self>::uninit();
        // SAFETY: `init_in_place` writes every field, which the list it names holds to
        // the struct's fields at compile time.
        unsafe {
            Self::init_in_place(observer.as_mut_ptr());
            observer.assume_init()
        }
    }

    /// [`Self::new`], each registry held to the limits `limits` states ([`Self::limit_to`]).
    pub fn with_limits(limits: &crate::limits::SessionLimits) -> Self {
        let mut observer = Self::new();
        observer.limit_to(limits);
        observer
    }

    /// Write an observer with nothing registered at `at`, one registry at a time, so the
    /// observer is never a value of its own on any stack: the largest value this holds
    /// is one registry. The single list of fields, which [`Self::new`] shares.
    ///
    /// # Safety
    ///
    /// `at` must be aligned and valid for a write of `Self`. What it held is not
    /// dropped.
    // Not inlined: its temporaries (one registry each) would otherwise be part of the
    // frame of whoever calls it, for as long as that frame lives. The Zephyr node's
    // `run` is the node's loop.
    #[inline(never)]
    pub unsafe fn init_in_place(at: *mut Self) {
        use core::ptr::{self, addr_of_mut};
        // A field added to the observer and not written below would be read uninitialised.
        // This names every field with no `..`, so adding one without naming it here (and so
        // without writing it below) does not compile.
        let _every_field_is_written = |observer: &Self| {
            let Self {
                tables: _,
                #[cfg(all(feature = "alloc", feature = "switchboard"))]
                    switchboard: _,
                #[cfg(feature = "declare-subscriber")]
                    remote_subscribers: _,
                #[cfg(feature = "declare-queryable")]
                    remote_queryables: _,
                #[cfg(not(any(feature = "declare-subscriber", feature = "declare-queryable")))]
                    matching: _,
                #[cfg(feature = "liveliness-token")]
                    liveliness: _,
                #[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
                    token_holders: _,
            } = observer;
        };
        // Each gated statement opens with the path `ptr::write(`, not with the
        // `addr_of_mut!` macro: the feature-public-surface census reads a gated
        // line that starts with a macro call as a macro that may expand to a public
        // item, and a statement here is not one.
        // SAFETY: the caller's; each field the list above names is written once through a
        // pointer to it.
        unsafe {
            ObserverTables::init_empty_at(addr_of_mut!((*at).tables));
            #[cfg(all(feature = "alloc", feature = "switchboard"))]
            ptr::write(addr_of_mut!((*at).switchboard), SwitchboardRegistry::new());
            #[cfg(feature = "declare-subscriber")]
            ptr::write(
                addr_of_mut!((*at).remote_subscribers),
                RemoteSubscriberTable::with_sink_backing(),
            );
            #[cfg(feature = "declare-queryable")]
            ptr::write(
                addr_of_mut!((*at).remote_queryables),
                RemoteQueryableTable::with_sink_backing(),
            );
            #[cfg(not(any(feature = "declare-subscriber", feature = "declare-queryable")))]
            ptr::write(addr_of_mut!((*at).matching), core::marker::PhantomData);
            #[cfg(feature = "liveliness-token")]
            ptr::write(
                addr_of_mut!((*at).liveliness),
                LivelinessRegistry::with_sink_backing(),
            );
            #[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
            ptr::write(addr_of_mut!((*at).token_holders), TokenHolders::new());
        }
    }
}

/// The rows of a [`SlotObserverOf`] of a policy a description places apart from its application
/// tables', which a region lays out beside it: the declaration watchers' lists, at the build's
/// bound. The lent policy's are no value and stand only for the region's offsets.
pub struct ObserverRegionRows<K: ObserverSinks, P: crate::bounded::LaidOut = crate::bounded::Region>
{
    #[cfg(feature = "declare-subscriber")]
    remote_subscribers: crate::decl_sink::DeclObserverRows<K::Declared, K::Undeclared>,
    #[cfg(feature = "declare-queryable")]
    remote_queryables: crate::decl_sink::DeclObserverRows<K::Declared, K::Undeclared>,
    #[cfg(feature = "liveliness-token")]
    liveliness: crate::decl_sink::DeclObserverRows<K::Declared, K::Undeclared>,
    _sinks: core::marker::PhantomData<(K, P)>,
}

// SAFETY: every field is rows of `MaybeUninit` (`ZeroEmpty`), holding no value until placed.
unsafe impl<K: ObserverSinks, P: crate::bounded::LaidOut> crate::bounded::ZeroEmpty
    for ObserverRegionRows<K, P>
{
}

/// The lines a description holds for one [`SlotObserverOf`] apart from its application tables', at
/// most: three watcher pairs'.
pub const SLOT_OBSERVER_LINES: usize = 3 * crate::decl_sink::DECL_OBSERVER_LINES;

// SAFETY: of the region policy, at all zero bytes: the application tables are `ZeroEmpty` (the
// bound), each watcher table is one of the region policy (`ZeroEmpty`), and the matching sink's
// place holds no byte. A build with the heap's switchboard keeps a registry that is not empty at
// zero bytes, and has no observer of the region policy.
#[cfg(not(all(feature = "alloc", feature = "switchboard")))]
unsafe impl<K: ObserverSinks, M: MatchingReport> crate::bounded::ZeroEmpty
    for SlotObserverOf<K, crate::bounded::Region, M>
where
    K::Tables<crate::bounded::Region>: crate::bounded::ZeroEmpty,
{
}

impl<K: ObserverSinks, P: crate::bounded::LaidOut, M: MatchingReport> SlotObserverOf<K, P, M> {
    /// The description of an observer at `at` and, in a region, its [`ObserverRegionRows`] at
    /// `rows`, apart from its application tables, which a region describes by their own type
    /// (`SessionTables::places` at the offset of [`Self::tables`]): the lines of the watchers'
    /// lists the build keeps.
    pub const fn places(
        at: usize,
        rows: usize,
    ) -> crate::bounded::RegionLines<SLOT_OBSERVER_LINES> {
        let lines = crate::bounded::RegionLines::EMPTY;
        #[cfg(feature = "declare-subscriber")]
        let lines = lines.with(
            &RemoteSubscriberTable::<K::Declared, K::Undeclared, P, M>::places(
                at.wrapping_add(core::mem::offset_of!(Self, remote_subscribers)),
                rows.wrapping_add(core::mem::offset_of!(
                    ObserverRegionRows<K, P>,
                    remote_subscribers
                )),
            ),
            0,
        );
        #[cfg(feature = "declare-queryable")]
        let lines = lines.with(
            &RemoteQueryableTable::<K::Declared, K::Undeclared, P, M>::places(
                at.wrapping_add(core::mem::offset_of!(Self, remote_queryables)),
                rows.wrapping_add(core::mem::offset_of!(
                    ObserverRegionRows<K, P>,
                    remote_queryables
                )),
            ),
            0,
        );
        #[cfg(feature = "liveliness-token")]
        let lines = lines.with(
            &LivelinessRegistry::<K::Declared, K::Undeclared, P>::places(
                at.wrapping_add(core::mem::offset_of!(Self, liveliness)),
                rows.wrapping_add(core::mem::offset_of!(ObserverRegionRows<K, P>, liveliness)),
            ),
            0,
        );
        let _ = (at, rows);
        lines
    }
}

impl<K: ObserverSinks, M: MatchingReport> SlotObserverOf<K, Lent, M> {
    /// The description of an observer of the lent policy apart from its application tables, the
    /// region's of the same lists: the lines [`Self::lent`] lends beside the tables and
    /// [`Self::arena_bytes`] counts, from the observer's start.
    const LINES: crate::bounded::RegionLines<SLOT_OBSERVER_LINES> = Self::places(0, 0);

    /// An observer with nothing registered whose application tables are lent from `arena`, as
    /// many rows each as `rows` states (the subscriptions' table reads its own of them,
    /// [`LentTables::lend`]), their keys kept in `keys`, the session's key arena, and
    /// held to `limits` as [`SlotObserverOf::with_limits`] holds one. The declaration watchers'
    /// lists are lent after the tables through the observer's description
    /// ([`SlotObserverOf::places`]), as many rows each list as `limits` admits watchers
    /// ([`Self::decl_watcher_rows`]). Refused, the rows lent so far going back with the arena,
    /// when the arena has not the room, or when `limits` admits more watchers than the build, or
    /// `rows` more of a table's rows than the build.
    pub fn lent(
        arena: &mut Arena,
        keys: KeySpace,
        rows: <K::Tables<Lent> as LentTables>::Rows,
        limits: &crate::limits::SessionLimits,
    ) -> Result<Self, LendRefused>
    where
        K::Tables<Lent>: LentTables,
    {
        let counts = Self::list_counts(limits)?;
        let mut observer = Self::over(LentTables::lend(arena, keys, rows)?);
        let mut lend = crate::bounded::TableLender::new(arena);
        // SAFETY: the description is this type's: each line names a list of `observer`, which
        // holds no value, and states the bytes of its rows (`SeqPlace::of`); `observer` is
        // reached by nothing else during the call.
        unsafe {
            crate::bounded::lend_seqs(
                core::ptr::NonNull::from(&mut observer).cast::<u8>(),
                Self::LINES.seq_lines(),
                &counts,
                &mut lend,
            );
        }
        lend.finish()?;
        observer.limit_to(limits);
        Ok(observer)
    }

    /// An observer with nothing registered over `tables`, its declaration watchers' lists lent no
    /// rows: what [`Self::lent`] lends those into, and what a walk of a description that holds
    /// the observer's lines among others' lends them where it lies ([`SlotObserverOf::places`],
    /// under [`Self::list_counts`]), the tables' lines with them.
    pub fn over(tables: K::Tables<Lent>) -> Self {
        Self {
            tables,
            #[cfg(all(feature = "alloc", feature = "switchboard"))]
            switchboard: SwitchboardRegistry::new(),
            #[cfg(feature = "declare-subscriber")]
            remote_subscribers: RemoteSubscriberTable::default(),
            #[cfg(feature = "declare-queryable")]
            remote_queryables: RemoteQueryableTable::default(),
            #[cfg(not(any(feature = "declare-subscriber", feature = "declare-queryable")))]
            matching: core::marker::PhantomData,
            #[cfg(feature = "liveliness-token")]
            liveliness: LivelinessRegistry::default(),
            #[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
            token_holders: TokenHolders::new(),
        }
    }

    /// The counts the lines of the observer's own lists are lent under `limits`: as many rows of
    /// each declaration watcher list as `limits` admits watchers ([`Self::decl_watcher_rows`]).
    /// Refused when `limits` admits more watchers than the build. A build that keeps no watcher
    /// list describes none, and lends none a row.
    pub fn list_counts(
        limits: &crate::limits::SessionLimits,
    ) -> Result<crate::bounded::RowCounts, LendRefused> {
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token"
        ))]
        let watchers = Self::decl_watcher_rows(limits)?;
        #[cfg(not(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token"
        )))]
        let watchers = {
            let _ = limits;
            0
        };
        Ok(Self::counts(watchers))
    }

    /// The counts the lines of the observer's description are lent: `watchers` rows of each
    /// watcher list.
    const fn counts(watchers: usize) -> crate::bounded::RowCounts {
        crate::bounded::RowCounts::NONE.with(crate::bounded::RowCount::DeclWatchers, watchers)
    }

    /// How many rows [`Self::lent`] lends each declaration watcher list under `limits`: the
    /// session's `MAX_DECL_OBSERVERS`, under the build's, as the arena that holds them counts it.
    /// Refused past the build's value. A build that states no value of it lends its lists no row,
    /// as their type holds none.
    pub fn decl_watcher_rows(limits: &crate::limits::SessionLimits) -> Result<usize, LendRefused> {
        Self::watcher_rows_under::<{ caps::MAX_DECL_OBSERVERS }>(limits.max_decl_observers())
    }

    /// The rows `value` lends a declaration watcher list whose type holds `CEILING`, the build's
    /// value of the limit: refused past it, none where the build states no value.
    fn watcher_rows_under<const CEILING: usize>(value: Quota) -> Result<usize, LendRefused> {
        match value.lent_under(Quota::at_most(CEILING)) {
            Ok(rows) => Ok(rows),
            Err(UnlentRows::OverCeiling { value, ceiling }) => Err(LendRefused::OverCeiling {
                rows: value,
                ceiling,
            }),
            Err(UnlentRows::NoCeiling) => Ok(0),
        }
    }

    /// The bytes of an arena [`Self::lent`] takes beside the application's tables for `watchers`
    /// rows of each watcher list: its description's lines summed. `None` past the address space.
    pub const fn arena_bytes(watchers: usize) -> Option<usize> {
        crate::bounded::seq_bytes(Self::LINES.seq_lines(), &Self::counts(watchers))
    }
}

#[cfg(feature = "alloc")]
impl<K: ObserverSinks, M: MatchingReport> SlotObserverOf<K, crate::bounded::OnUse, M> {
    /// An observer with nothing registered whose application tables are each of at most the rows
    /// `rows` states (the tables read their own of them, [`CountedTables::counted`]), under the
    /// build's bound, taken at each table's first row, their keys counted against `keys`, the
    /// session's key budget, and held to `limits` as [`SlotObserverOf::with_limits`] holds one.
    /// The declaration watchers' lists hold as many rows each as `limits` admits watchers, taken
    /// at each list's first watcher. Refused only when `limits` admits more watchers than the
    /// build, as [`SlotObserverOf::lent`] refuses it: nothing is taken here.
    pub fn counted(
        keys: crate::on_use::BudgetKeys,
        rows: <K::Tables<crate::bounded::OnUse> as CountedTables>::Rows,
        limits: &crate::limits::SessionLimits,
    ) -> Result<Self, LendRefused>
    where
        K::Tables<crate::bounded::OnUse>: CountedTables,
    {
        // The rows of a watcher list are the session's `MAX_DECL_OBSERVERS` whatever the policy.
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token"
        ))]
        let watchers = SlotObserverOf::<K, Lent, M>::decl_watcher_rows(limits)?;
        let mut observer = Self {
            tables: <K::Tables<crate::bounded::OnUse> as CountedTables>::counted(keys, rows),
            #[cfg(all(feature = "alloc", feature = "switchboard"))]
            switchboard: SwitchboardRegistry::new(),
            #[cfg(feature = "declare-subscriber")]
            remote_subscribers: RemoteSubscriberTable::counted(watchers),
            #[cfg(feature = "declare-queryable")]
            remote_queryables: RemoteQueryableTable::counted(watchers),
            #[cfg(not(any(feature = "declare-subscriber", feature = "declare-queryable")))]
            matching: core::marker::PhantomData,
            #[cfg(feature = "liveliness-token")]
            liveliness: LivelinessRegistry::counted(watchers),
            #[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
            token_holders: TokenHolders::new(),
        };
        observer.limit_to(limits);
        Ok(observer)
    }
}

impl<K: ObserverSinks, P: Storage, M: MatchingReport> SlotObserverOf<K, P, M> {
    /// Hold each registry to the limits `limits` states: what the creator of the session resolved
    /// for it. A table reads its bound here and never from the build. In place, as the observer of a
    /// node is built where it stays ([`ObserverCell::init_with`]) and is never a value; what each
    /// registry holds is kept, and what it is asked for next is held to the new quota, so a node
    /// states its limits before it registers. The tables of each peer, which this observer does not
    /// hold, are held to the same limits by [`PeerTables::limit_to`].
    pub fn limit_to(&mut self, limits: &crate::limits::SessionLimits) {
        self.tables.hold_to(limits);
        #[cfg(feature = "declare-subscriber")]
        self.remote_subscribers
            .limit_observers_to(limits.max_decl_observers_held());
        #[cfg(feature = "declare-queryable")]
        self.remote_queryables
            .limit_observers_to(limits.max_decl_observers_held());
        #[cfg(feature = "liveliness-token")]
        self.liveliness
            .limit_observers_to(limits.max_decl_observers_held());
    }

    /// Fan an [`IterationEvent`] of one session into every registry, against that
    /// session's `peers`. The subscriber side runs first so its alias absorb
    /// binds a `DeclKexpr` BEFORE the planes that resolve keyexprs through it.
    ///
    /// What a queryable stages goes to `peers.replies` / `peers.finals`, and a
    /// `Request` whose `Final` the table cannot hold never reaches one
    /// ([`crate::reply_stage`]). `requesters` is the session's own.
    ///
    /// Returns how many of the event's Pushes no subscription took
    /// (`SubscriberPeer::dispatch_iteration_event`), for a node that says so.
    // Not inlined, for the stack: each plane's fan leaves its temporaries in the frame it runs
    // in, and inlined into the session's `on_event` they are all there for the length of the
    // application layer's call.
    #[inline(never)]
    pub fn dispatch_event<Q: RequesterTables, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        event: IterationEvent<'_, '_>,
    ) -> usize
    where
        K::Delivery: SampleDelivery<K::Subscriber, K::SubscriberId>,
    {
        self.dispatch_event_among(
            cx,
            peers,
            requesters,
            event,
            &NoOtherPeers,
            TakenAhead::default(),
        )
    }

    /// [`Self::dispatch_event`] for a session that holds other faces: `others` is what their
    /// peers declare, counted by the matching verdicts beside this face's own. What the caller took
    /// of the event's records itself, before this, it says with `taken`, and the planes of those
    /// parts take nothing of them. Returns what [`Self::dispatch_event`] returns.
    // Each plane's fan below is a function of its own and not inlined here: inlined, the
    // temporaries of every plane (the views and records each decodes) are laid out in this one
    // frame, which the compiler does not overlap reliably, and the frame is held on every event
    // however few planes the event concerns. Out of line, the stack under this call is this frame
    // and the one plane running.
    #[inline(never)]
    pub fn dispatch_event_among<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        event: IterationEvent<'_, '_>,
        others: &O,
        taken: TakenAhead,
    ) -> usize
    where
        K::Delivery: SampleDelivery<K::Subscriber, K::SubscriberId>,
    {
        // A record is no event of the planes: it is taken by its kind, by the planes it names alone,
        // and a build that lends no record holds nothing in one.
        if let IterationEvent::InPlace(record) = event {
            #[cfg(wz_lent_records)]
            return self.dispatch_record_among(cx, peers, requesters, &record, others, taken);
            #[cfg(not(wz_lent_records))]
            {
                let _ = (record, others, taken);
                return 0;
            }
        }
        let untaken = peers
            .subscribers
            .dispatch_iteration_event(&mut self.tables, cx, event);
        let taken = Taken {
            replies: false,
            ahead: taken,
        };
        self.planes_beside_subscribers(cx, peers, requesters, event, others, taken);
        untaken
    }

    /// [`Self::dispatch_event_among`] for one record lent where its frame lies: the subscribers'
    /// side of it (`SubscriberPeer::dispatch_record`), then the one plane its kind names
    /// (`Self::planes_of_record`). Returns one when the record is a Push no subscription took,
    /// else none.
    #[inline(never)]
    #[cfg(wz_lent_records)]
    pub fn dispatch_record_among<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        others: &O,
        taken: TakenAhead,
    ) -> usize
    where
        K::Delivery: SampleDelivery<K::Subscriber, K::SubscriberId>,
    {
        let untaken = peers
            .subscribers
            .dispatch_record(&mut self.tables, cx, record);
        let taken = Taken {
            replies: false,
            ahead: taken,
        };
        self.planes_of_record(cx, peers, requesters, record, others, taken);
        untaken
    }

    /// [`Self::dispatch_record_among`] for a caller that hands a Push's sample out itself, one
    /// subscriber at a time (`SubscriberPeer::lend_in_place`): the subscribers' side takes a
    /// control record alone (`SubscriberPeer::take_control_of_record`), binding the aliases the
    /// planes after it resolve through, and no sample reaches `cx`, so a delivery that holds no
    /// sample is enough for it. What else the caller took itself it says with `taken`, as there.
    #[inline(never)]
    #[cfg(wz_lent_records)]
    pub fn dispatch_record_but_samples<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        others: &O,
        taken: TakenAhead,
    ) {
        peers
            .subscribers
            .take_control_of_record(&mut self.tables, record);
        let taken = Taken {
            replies: false,
            ahead: taken,
        };
        self.planes_of_record(cx, peers, requesters, record, others, taken);
    }

    /// [`Self::dispatch_event_among`] to every plane but the subscribers' and the answers to the
    /// pending gets and snapshots, for a caller that took the subscribers' side of each of the
    /// event's records and handed each answer to its get itself, in their order, before this
    /// (`SubscriberPeer::take_record`, `RequesterTables::dispatch_finals_of`): the planes below
    /// then resolve through the aliases the subscribers' side bound, as they do after it in
    /// [`Self::dispatch_event_among`], and a Final ends its get after its answers. What else the
    /// caller took itself it says with `taken`, as there.
    #[inline(never)]
    pub fn dispatch_event_beside_subscribers<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        event: IterationEvent<'_, '_>,
        others: &O,
        taken: TakenAhead,
    ) {
        let taken = Taken {
            replies: true,
            ahead: taken,
        };
        // A record is no event of the planes, as in `Self::dispatch_event_among`.
        if let IterationEvent::InPlace(record) = event {
            #[cfg(wz_lent_records)]
            self.planes_of_record(cx, peers, requesters, &record, others, taken);
            #[cfg(not(wz_lent_records))]
            let _ = record;
            return;
        }
        self.planes_beside_subscribers(cx, peers, requesters, event, others, taken);
    }

    /// A Response or a ResponseFinal of one session lent where its frame lies, handed to the
    /// session's pending gets `replies` alone, the peer's keys resolved through the two id spaces
    /// as [`Self::dispatch_event`] resolves them: no other plane reads a reply, so a caller that
    /// tells the record's kind hands it here and spares the fan over every plane, as zenoh-pico's
    /// dispatch picks a reply's handler by the message's kind
    /// (`vendor/zenoh-pico/src/session/rx.c` @ `case _Z_N_RESPONSE_FINAL:`). The table's ids each
    /// name one entry ([`ReplyRegistry::dispatch_lent_reply`]).
    #[cfg(any(
        feature = "codec-response",
        all(feature = "codec-frame", feature = "codec-response-final")
    ))]
    pub fn dispatch_reply<R: ReplySink, Q: Storage, T: Storage>(
        &self,
        peers: &PeerTables<T>,
        replies: &mut ReplyRegistry<R, Q>,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
    ) {
        let peer_table = peers
            .subscribers
            .mapping_spaces_over(self.tables.own_space());
        replies.dispatch_lent_reply(record, peer_table);
    }

    /// The planes that tell what a peer declares (its subscribers, its queryables and its tokens),
    /// for the one owned `Declare` `message` of a frame whose dispatch leaves them its Declares
    /// (`TakenAhead::declares`): as [`Self::dispatch_event_among`] tells them each of the frame's,
    /// against the same id spaces and matching verdicts, so a caller can hand out what one message
    /// told before the next is dispatched. A message that is no `Declare` tells nothing.
    #[cfg(feature = "alloc")]
    #[inline(never)]
    pub fn dispatch_declare_message<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        peers: &mut PeerTables<T>,
        requesters: &Q,
        message: &crate::network_message::NetworkMessage,
        others: &O,
    ) {
        let messages = core::slice::from_ref(message);
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token"
        ))]
        let peer_table = peers
            .subscribers
            .mapping_spaces_over(self.tables.own_space());
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own_tables = &self.tables;
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own = |criterion: &crate::declare::remote::Criterion| {
            Self::own_half(own_tables, others, criterion)
        };
        #[cfg(feature = "declare-subscriber")]
        self.remote_subscribers.dispatch_messages_of_kind(
            &mut peers.remote_subscribers,
            messages,
            peer_table,
            &own,
        );
        #[cfg(feature = "declare-queryable")]
        self.remote_queryables.dispatch_messages_of_kind(
            &mut peers.remote_queryables,
            messages,
            peer_table,
            &own,
        );
        #[cfg(all(feature = "liveliness-token", feature = "liveliness-get"))]
        self.liveliness
            .dispatch_messages_unclaimed(messages, peer_table, &|id| requesters.claims(id));
        #[cfg(all(feature = "liveliness-token", not(feature = "liveliness-get")))]
        self.liveliness.dispatch_messages(messages, peer_table);
        let _ = (&peers, requesters, messages, others);
    }

    /// The session's own half of a matching verdict of either kind, with what the other faces'
    /// peers declare: a publisher's from the session's own subscribers its locality admits, a
    /// querier's from its own queryables so, each or else from the other faces. Each kind's table
    /// asks it of its own kind's criteria alone, so a kind the build keeps no table of answers no.
    // Out of line: the fan, the one message's dispatch and the flush each hand a closure that
    // calls this one body, not a copy of it for each kind.
    #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
    #[inline(never)]
    fn own_half<O: OtherPeers>(
        tables: &K::Tables<P>,
        others: &O,
        criterion: &crate::declare::remote::Criterion,
    ) -> bool {
        use crate::declare::remote::Criterion;
        // Without subscribers and without queryables of its own, the session reads no table here.
        #[cfg(not(any(
            feature = "declare-subscriber",
            all(feature = "declare-queryable", feature = "query-queryable")
        )))]
        let _ = tables;
        crate::declare::holds_watches::<M>()
            && match criterion {
                #[cfg(feature = "declare-subscriber")]
                Criterion::Publisher(c) => c.matches_local(tables) || others.subscribes(c),
                #[cfg(not(feature = "declare-subscriber"))]
                Criterion::Publisher(_) => false,
                #[cfg(feature = "declare-queryable")]
                Criterion::Querier(c) => {
                    #[cfg(feature = "query-queryable")]
                    let here = c.matches_local(tables.queryables());
                    #[cfg(not(feature = "query-queryable"))]
                    let here = false;
                    here || others.answers(c)
                }
                #[cfg(not(feature = "declare-queryable"))]
                Criterion::Querier(_) => false,
            }
    }

    /// The planes of one record lent where its frame lies after the subscribers' side, each reached
    /// by the record's kind alone, as zenoh-pico's dispatch switches on the record's tag once
    /// (`vendor/zenoh-pico/src/session/rx.c` @ `switch (msg->_tag) {`): a Request to the
    /// queryables, a Declare to the peer's tokens, the declaration planes and the pending
    /// snapshots, an Interest to the answers of the session's tokens, a reply to the pending gets,
    /// and what the caller took itself (`taken`) to none. A Push is the subscribers' alone.
    /// Inlined into each of its calls, so each keeps the one frame the planes' calls are made from.
    #[inline(always)]
    #[cfg(wz_lent_records)]
    fn planes_of_record<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        others: &O,
        taken: Taken,
    ) {
        use crate::driver_loop::RecordKind;
        match record.kind() {
            RecordKind::Push => {}
            RecordKind::Request => {
                #[cfg(feature = "query-queryable")]
                self.queries_of_record(cx, peers, record, taken);
            }
            RecordKind::Declare => {
                #[cfg(feature = "codec-declare")]
                self.declarations_of_record(cx, peers, requesters, record, others, taken);
            }
            RecordKind::Interest => {
                // A build that answers no peer's Interest (`interest-answer` off) stages none, as
                // the subscriber plane does.
                #[cfg(all(feature = "liveliness-token", feature = "interest-answer"))]
                peers.token_answers.answer_record(
                    self.tables.held_tokens(),
                    record,
                    peers
                        .subscribers
                        .mapping_spaces_over(self.tables.own_space()),
                );
            }
            RecordKind::Response | RecordKind::ResponseFinal => {
                #[cfg(any(
                    feature = "codec-response",
                    feature = "codec-response-final",
                    feature = "liveliness-get"
                ))]
                self.replies_of_record(peers, requesters, record, taken);
            }
            // A mesh's topology is the routing host's, which reads it beside the session.
            RecordKind::Oam => {}
        }
        // Read by the planes the build has, which a build with none of them lacks.
        let _ = (&cx, &peers, &requesters, others, taken.replies);
    }

    /// The queryables' plane of a Request lent where its frame lies, unless the caller took it
    /// (`TakenAhead::queries`): resolved through both id spaces while the queryables are asked,
    /// so the tables lend the two apart.
    #[inline(always)]
    #[cfg(all(wz_lent_records, feature = "query-queryable"))]
    fn queries_of_record<T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        taken: Taken,
    ) {
        if taken.ahead.queries {
            return;
        }
        // Tables that keep no queryable hand queryables none of which is reached, so a peer's query
        // is ended as one no queryable answers (`QueryTables::queries_mut`).
        let (own, queryables) = self.tables.queries_mut();
        let spaces = peers.subscribers.mapping_spaces_over(own);
        peers.queries.dispatch_record(
            queryables,
            cx,
            record,
            spaces,
            &mut peers.replies,
            &mut peers.finals,
        );
    }

    /// The planes of a Declare lent where its frame lies, in the order the planes of an event take
    /// it: the peer's tokens told to the liveliness subscribers (or their histories marked alone,
    /// where the caller took each token: `TakenAhead::tokens`), the listeners on what the peer
    /// declares with the session's own half of each kind's matching verdict, and the pending
    /// snapshots unless the caller handed them their answers (`Taken::replies`). A
    /// `Declare(DeclToken)` whose outer `interest_id` names a pending liveliness GET belongs to
    /// that GET and to no subscriber.
    #[inline(always)]
    #[cfg(all(wz_lent_records, feature = "codec-declare"))]
    fn declarations_of_record<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        others: &O,
        taken: Taken,
    ) {
        #[cfg(feature = "liveliness-subscriber")]
        {
            #[cfg(feature = "liveliness-get")]
            let claimed = |id: u64| requesters.claims(id);
            #[cfg(not(feature = "liveliness-get"))]
            let claimed = |_: u64| false;
            let (own, subscribers) = self.tables.liveliness_mut();
            if taken.ahead.tokens {
                if let Some(subscribers) = subscribers {
                    crate::declare::liveliness_subscriber::mark_history_of_record(
                        subscribers,
                        record,
                        &claimed,
                    );
                }
            } else {
                let spaces = peers.subscribers.mapping_spaces_over(own);
                match subscribers {
                    Some(subscribers) => {
                        #[cfg(feature = "shared-application-half")]
                        let subscribers = &mut CountedSubscribers {
                            subs: subscribers,
                            holders: &mut self.token_holders,
                        };
                        peers.tokens.dispatch_record_unclaimed(
                            subscribers,
                            cx,
                            record,
                            spaces,
                            &claimed,
                        )
                    }
                    // Tables that keep no liveliness subscriber still keep the peer's tokens.
                    None => peers.tokens.dispatch_record_unclaimed(
                        &mut crate::session_tables::AbsentTable::<
                            <K::Tables<P> as LivelinessTables<
                                K::LivelinessSubscriber,
                                K::LivelinessSubscriberId,
                            >>::LivelinessSubscribers,
                        >::new(),
                        cx,
                        record,
                        spaces,
                        &claimed,
                    ),
                }
            }
        }
        // The two id spaces this session resolves through, as the subscriber side just refreshed
        // them: an `M=0` alias names an id WE declared and is answered out of the right table.
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token",
            feature = "liveliness-get",
        ))]
        let peer_table = peers
            .subscribers
            .mapping_spaces_over(self.tables.own_space());
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own_tables = &self.tables;
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own = |criterion: &crate::declare::remote::Criterion| {
            Self::own_half(own_tables, others, criterion)
        };
        #[cfg(feature = "declare-subscriber")]
        self.remote_subscribers.dispatch_record_of_kind(
            &mut peers.remote_subscribers,
            record,
            peer_table,
            &own,
        );
        #[cfg(feature = "declare-queryable")]
        self.remote_queryables.dispatch_record_of_kind(
            &mut peers.remote_queryables,
            record,
            peer_table,
            &own,
        );
        #[cfg(all(feature = "liveliness-token", feature = "liveliness-get"))]
        self.liveliness
            .dispatch_record_unclaimed(record, peer_table, &|id| requesters.claims(id));
        #[cfg(all(feature = "liveliness-token", not(feature = "liveliness-get")))]
        self.liveliness
            .dispatch_record_unclaimed(record, peer_table, &|_| false);
        #[cfg(feature = "liveliness-get")]
        if !taken.replies {
            requesters.dispatch_record(record, peer_table);
        }
        // Read by the planes the build has, which a build with none of them lacks.
        let _ = (&cx, &peers, &requesters, record, others, taken.ahead);
    }

    /// The pending gets' plane of a Response or a ResponseFinal lent where its frame lies, unless
    /// the caller handed it to its get itself (`Taken::replies`).
    #[inline(always)]
    #[cfg(all(
        wz_lent_records,
        any(
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "liveliness-get"
        )
    ))]
    fn replies_of_record<Q: RequesterTables, T: Storage>(
        &self,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        taken: Taken,
    ) {
        if !taken.replies {
            requesters.dispatch_record(
                record,
                peers
                    .subscribers
                    .mapping_spaces_over(self.tables.own_space()),
            );
        }
    }

    /// The planes after the subscribers' side of an event, the pending gets and snapshots told
    /// its answers and the queryables its queries unless the caller took them (`taken`). Inlined into each of its calls, so each keeps the one
    /// frame the planes' temporaries lie in.
    #[inline(always)]
    fn planes_beside_subscribers<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        event: IterationEvent<'_, '_>,
        others: &O,
        taken: Taken,
    ) {
        // A peer's query is resolved through both id spaces while the queryables are asked, so
        // the tables lend the two apart.
        #[cfg(feature = "query-queryable")]
        if !taken.ahead.queries {
            let (own, queryables) = self.tables.queries_mut();
            let spaces = peers.subscribers.mapping_spaces_over(own);
            peers.queries.dispatch_iteration_event(
                queryables,
                cx,
                event,
                spaces,
                &mut peers.replies,
                &mut peers.finals,
            );
        }
        // A peer's token is resolved through both id spaces while the liveliness subscribers are
        // told, so the tables lend the two apart. A `Declare(DeclToken)` whose outer
        // `interest_id` names a pending liveliness GET belongs to that GET and to no subscriber.
        #[cfg(feature = "liveliness-subscriber")]
        {
            #[cfg(feature = "liveliness-get")]
            let claimed = |id: u64| requesters.claims(id);
            #[cfg(not(feature = "liveliness-get"))]
            let claimed = |_: u64| false;
            let (own, subscribers) = self.tables.liveliness_mut();
            if taken.ahead.tokens {
                if let Some(subscribers) = subscribers {
                    crate::declare::liveliness_subscriber::mark_histories_unclaimed(
                        subscribers,
                        event,
                        &claimed,
                    );
                }
            } else {
                let spaces = peers.subscribers.mapping_spaces_over(own);
                match subscribers {
                    Some(subscribers) => {
                        #[cfg(feature = "shared-application-half")]
                        let subscribers = &mut CountedSubscribers {
                            subs: subscribers,
                            holders: &mut self.token_holders,
                        };
                        peers.tokens.dispatch_iteration_event_unclaimed(
                            subscribers,
                            cx,
                            event,
                            spaces,
                            &claimed,
                        )
                    }
                    // Tables that keep no liveliness subscriber still keep the peer's tokens.
                    None => peers.tokens.dispatch_iteration_event_unclaimed(
                        &mut crate::session_tables::AbsentTable::<
                            <K::Tables<P> as LivelinessTables<
                                K::LivelinessSubscriber,
                                K::LivelinessSubscriberId,
                            >>::LivelinessSubscribers,
                        >::new(),
                        cx,
                        event,
                        spaces,
                        &claimed,
                    ),
                }
            }
        }
        // The two id spaces this session resolves through, as the subscriber side
        // just refreshed them (R311y739): an `M=0` alias names an id WE declared
        // and is answered out of the right table on every plane.
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token",
            feature = "liveliness-get",
            feature = "codec-response",
            feature = "codec-response-final",
        ))]
        let peer_table = peers
            .subscribers
            .mapping_spaces_over(self.tables.own_space());
        // R311y788 -- the remote-subscriber fan carries the session-local half of
        // the matching verdict, read from the sibling subscriber table.
        // A caller that dispatches each Declare of an owned frame itself
        // (`TakenAhead::declares`) leaves the frame's to the planes below it alone.
        let declares = !(taken.ahead.declares && owned_frame(event));
        // The session's own half of every kind's verdict, which each kind's table asks of its own
        // kind's criteria alone (`dispatch_iteration_event_of_kind`).
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own_tables = &self.tables;
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own = |criterion: &crate::declare::remote::Criterion| {
            Self::own_half(own_tables, others, criterion)
        };
        #[cfg(feature = "declare-subscriber")]
        if declares {
            self.remote_subscribers.dispatch_iteration_event_of_kind(
                &mut peers.remote_subscribers,
                event,
                peer_table,
                &own,
            );
        }
        #[cfg(feature = "declare-queryable")]
        if declares {
            self.remote_queryables.dispatch_iteration_event_of_kind(
                &mut peers.remote_queryables,
                event,
                peer_table,
                &own,
            );
        }
        // A `Declare(DeclToken)` whose outer `interest_id` names a pending
        // liveliness GET belongs to that GET and to no observer plane (zenoh
        // answers the query and returns first): the claim is per id.
        #[cfg(all(feature = "liveliness-token", feature = "liveliness-get"))]
        if declares {
            self.liveliness
                .dispatch_iteration_event_unclaimed(event, peer_table, &|id| requesters.claims(id));
        }
        #[cfg(all(feature = "liveliness-token", not(feature = "liveliness-get")))]
        if declares {
            self.liveliness.dispatch_iteration_event(event, peer_table);
        }
        // Read only by the declaration planes, which a build with none of them lacks.
        #[cfg(not(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token"
        )))]
        let _ = declares;
        // R283 -- stage an interest-response for each inbound non-final liveliness
        // Interest, whole chains or none, into THIS session's staging. A build that answers no
        // peer's Interest (`interest-answer` off) stages none, as the subscriber plane does
        // (`SubscriberPeer`'s `ignore_subscriber_interest`).
        #[cfg(all(feature = "liveliness-token", feature = "interest-answer"))]
        {
            peers.token_answers.answer_iteration_event(
                self.tables.held_tokens(),
                event,
                peer_table,
            );
        }
        #[cfg(any(
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "liveliness-get"
        ))]
        if taken.replies {
            requesters.dispatch_finals_of(event);
        } else {
            requesters.dispatch_iteration_event(event, peer_table);
        }
        // Consumed only by the arms above, which a build with none of them lacks.
        #[cfg(not(any(
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "liveliness-get"
        )))]
        let _ = (&requesters, taken.replies);
        // Read only by the queries' plane, which a build with no queryable lacks.
        #[cfg(not(feature = "query-queryable"))]
        let _ = taken.ahead.queries;
        let _ = (&peers, &cx, event, others);
    }

    /// Drain what the last [`Self::dispatch_event`] staged for this session
    /// through its send path: the replies, the answers to its interests, the
    /// terminated-get prunes, and last the `Final`s, so every Reply for a request
    /// precedes the `Final` that ends it.
    pub fn flush_pending<S, Q: RequesterTables, T: Storage>(
        &mut self,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        actions: &S,
    ) where
        S: ResponseSink + DeclareReplySink + LivelinessGetPrune,
    {
        if peers.finals.is_empty() && !stages_replies(peers, requesters) {
            return;
        }
        // One burst: the replies and the `Final` that ends them leave as one frame, where each
        // would be a datagram of its own (see `ResponseSink::begin_burst`).
        let burst = actions.begin_burst();
        self.drain_query_replies(peers, actions);
        #[cfg(all(
            feature = "interest-answer",
            any(feature = "declare-subscriber", feature = "liveliness-token")
        ))]
        self.drain_declare_replies(peers, actions);
        self.drain_get_prunes(requesters, actions);
        self.drain_query_finals(peers, actions);
        actions.end_burst(burst);
    }

    /// [`Self::flush_pending`] without the `Final`s: the replies, the answers to the
    /// session's interests and the terminated-get prunes leave through `actions`, and
    /// what is owed in `peers.finals` stays staged. For a host that holds each `Final`
    /// behind the queries a callback may still answer, takes the owed ones with
    /// [`FinalStage::take_owed`](crate::reply_stage::FinalStage::take_owed), which leaves
    /// `peers.finals` its quota, and sends each when the last of them has, so no `Final`
    /// overtakes a reply. The replies it drains are one burst, as
    /// `flush_pending`'s are.
    pub fn flush_pending_replies<S, Q: RequesterTables, T: Storage>(
        &mut self,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        actions: &S,
    ) where
        S: ResponseSink + DeclareReplySink + LivelinessGetPrune,
    {
        if !stages_replies(peers, requesters) {
            return;
        }
        let burst = actions.begin_burst();
        self.drain_query_replies(peers, actions);
        #[cfg(all(
            feature = "interest-answer",
            any(feature = "declare-subscriber", feature = "liveliness-token")
        ))]
        self.drain_declare_replies(peers, actions);
        self.drain_get_prunes(requesters, actions);
        actions.end_burst(burst);
    }

    /// Fan and drain in one call: [`Self::dispatch_event`] then
    /// [`Self::flush_pending`], the shape a session's `on_event` takes.
    pub fn dispatch<S, Q: RequesterTables, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        event: IterationEvent<'_, '_>,
        actions: &S,
    ) where
        S: ResponseSink + DeclareReplySink + LivelinessGetPrune,
        K::Delivery: SampleDelivery<K::Subscriber, K::SubscriberId>,
    {
        self.dispatch_event(cx, peers, requesters, event);
        self.flush_pending(peers, requesters, actions);
    }

    /// Fan an event into the statechart switchboard against the session's alias
    /// table; see [`crate::observer::ApplicationLayerObserver::dispatch_switchboard`].
    #[cfg(all(feature = "alloc", feature = "switchboard"))]
    pub fn dispatch_switchboard<T: Storage>(
        &self,
        peers: &PeerTables<T>,
        event: IterationEvent<'_, '_>,
        injector: &mut dyn EventInjector,
    ) -> usize {
        self.switchboard.dispatch_iteration_event(
            event,
            peers
                .subscribers
                .mapping_spaces_over(self.tables.own_space()),
            injector,
        )
    }

    /// The link of this session was lost: every token its peer had declared is
    /// flushed, delivering a `Delete` to each matching subscriber. Returns the
    /// count. A no-op without `liveliness-subscriber`.
    pub fn flush_liveliness_on_link_loss<T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
    ) -> usize {
        #[cfg(feature = "liveliness-subscriber")]
        {
            let (_, subscribers) = self.tables.liveliness_mut();
            match subscribers {
                Some(subscribers) => {
                    #[cfg(feature = "shared-application-half")]
                    let subscribers = &mut CountedSubscribers {
                        subs: subscribers,
                        holders: &mut self.token_holders,
                    };
                    peers
                        .tokens
                        .flush_on_link_loss_while(subscribers, cx, &mut || true)
                        .0
                }
                None => {
                    peers
                        .tokens
                        .flush_on_link_loss_while(
                            &mut crate::session_tables::AbsentTable::<
                                <K::Tables<P> as LivelinessTables<
                                    K::LivelinessSubscriber,
                                    K::LivelinessSubscriberId,
                                >>::LivelinessSubscribers,
                            >::new(),
                            cx,
                            &mut || true,
                        )
                        .0
                }
            }
        }
        #[cfg(not(feature = "liveliness-subscriber"))]
        {
            let _ = (cx, peers);
            0
        }
    }

    /// [`Self::flush_liveliness_on_link_loss`] a token at a time while `room` says the next
    /// token's `Delete` can be taken: the tokens left stay with `peers` for a later call. Whether
    /// none is left.
    pub fn flush_liveliness_on_link_loss_while<T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        room: &mut dyn FnMut() -> bool,
    ) -> bool {
        self.flush_tokens_on_link_loss_while(cx, &mut peers.tokens, room)
    }

    /// [`Self::flush_liveliness_on_link_loss_while`] of tokens held apart from the tables of the
    /// peer that declared them: a table split off them (`PeerTokens::split_off`) or the relation
    /// of the tokens of the faces that went (`OwedTokens`), what a face that went still owes.
    /// Whether none is left.
    pub fn flush_tokens_on_link_loss_while<T: crate::declare::liveliness_subscriber::LostTokens>(
        &mut self,
        cx: &mut K::Delivery,
        tokens: &mut T,
        room: &mut dyn FnMut() -> bool,
    ) -> bool {
        #[cfg(feature = "liveliness-subscriber")]
        {
            let (_, subscribers) = self.tables.liveliness_mut();
            match subscribers {
                Some(subscribers) => {
                    #[cfg(feature = "shared-application-half")]
                    let subscribers = &mut CountedSubscribers {
                        subs: subscribers,
                        holders: &mut self.token_holders,
                    };
                    tokens.flush_on_link_loss_while(subscribers, cx, room).1
                }
                None => {
                    tokens
                        .flush_on_link_loss_while(
                            &mut crate::session_tables::AbsentTable::<
                                <K::Tables<P> as LivelinessTables<
                                    K::LivelinessSubscriber,
                                    K::LivelinessSubscriberId,
                                >>::LivelinessSubscribers,
                            >::new(),
                            cx,
                            room,
                        )
                        .1
                }
            }
        }
        #[cfg(not(feature = "liveliness-subscriber"))]
        {
            let _ = (cx, tokens, room);
            true
        }
    }

    /// The link of this session was lost: every subscriber and queryable its peer
    /// had declared is gone, and the matching watches are re-evaluated against what
    /// remains. Returns the number of declarations dropped.
    pub fn flush_declarations_on_link_loss<T: Storage>(
        &mut self,
        peers: &mut PeerTables<T>,
    ) -> usize {
        self.flush_declarations_on_link_loss_among(peers, &NoOtherPeers)
    }

    /// [`Self::flush_declarations_on_link_loss`] for a session that holds other faces: what their
    /// peers declare is counted by the matching verdicts the flush re-evaluates, so a listener
    /// another face's peer still satisfies keeps matching.
    pub fn flush_declarations_on_link_loss_among<O: OtherPeers, T: Storage>(
        &mut self,
        peers: &mut PeerTables<T>,
        others: &O,
    ) -> usize {
        #[allow(unused_mut)]
        let mut dropped = 0usize;
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own_tables = &self.tables;
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own = |criterion: &crate::declare::remote::Criterion| {
            Self::own_half(own_tables, others, criterion)
        };
        #[cfg(feature = "declare-subscriber")]
        {
            dropped = dropped.saturating_add(
                self.remote_subscribers
                    .flush_declarations_on_link_loss_of_kind(&mut peers.remote_subscribers, &own),
            );
        }
        #[cfg(feature = "declare-queryable")]
        {
            dropped = dropped.saturating_add(
                self.remote_queryables
                    .flush_declarations_on_link_loss_of_kind(&mut peers.remote_queryables, &own),
            );
        }
        let _ = (&peers, others);
        dropped
    }

    /// The staged replies, through `send_reply_parts`: each is read where it lies in
    /// the stage and handed to the sink as borrowed parts, so a sink with no allocator
    /// writes the `Response` from the row and builds no record, and a sink with a heap
    /// builds the owned one it always did. A reply whose bounded field overflows cannot
    /// be wire-encoded and is skipped, as on the AP.
    #[inline(never)]
    pub(crate) fn drain_query_replies<S: ResponseSink, T: Storage>(
        &mut self,
        peers: &mut PeerTables<T>,
        sink: &S,
    ) {
        #[cfg(feature = "query-queryable")]
        peers
            .replies
            .drain_parts(|parts| sink.send_reply_parts(parts));
        #[cfg(not(feature = "query-queryable"))]
        let _ = (peers, sink);
    }

    /// The `Final`s owed, through `send_response_final`.
    #[inline(never)]
    pub(crate) fn drain_query_finals<S: ResponseSink, T: Storage>(
        &mut self,
        peers: &mut PeerTables<T>,
        sink: &S,
    ) {
        #[cfg(all(feature = "query-queryable", feature = "codec-response-final"))]
        for (rid, qos) in peers.finals.drain_owed() {
            sink.send_response_final(rid, qos);
        }
        #[cfg(all(feature = "query-queryable", not(feature = "codec-response-final")))]
        peers.finals.drain_owed().for_each(drop);
        #[cfg(not(all(feature = "query-queryable", feature = "codec-response-final")))]
        let _ = (peers, sink);
    }

    /// The answers to the peer's interests: the subscriber interest chains first,
    /// then the liveliness ones, each batch's items before its terminating `Final`. A build that
    /// answers no Interest stages none and has no drain of them.
    #[cfg(all(
        feature = "interest-answer",
        any(feature = "declare-subscriber", feature = "liveliness-token")
    ))]
    #[inline(never)]
    pub(crate) fn drain_declare_replies<S: DeclareReplySink, T: Storage>(
        &mut self,
        peers: &mut PeerTables<T>,
        sink: &S,
    ) {
        #[cfg(feature = "declare-subscriber")]
        for item in peers.subscribers.take_staged_sub_interest_replies() {
            match &item {
                crate::pubsub::SubInterestReply::Final { interest_id } => {
                    sink.send_declare_final_reply(*interest_id)
                }
                crate::pubsub::SubInterestReply::Concrete { interest_id, .. } => {
                    if let Some((subscriber_id, keyexpr)) =
                        peers.subscribers.sub_interest_reply(&self.tables, &item)
                    {
                        sink.send_declare_subscriber_reply(subscriber_id, keyexpr, *interest_id);
                    }
                }
                // The AGGREGATE form resolves through the interest's kept row (`interest-future`).
                #[cfg(feature = "interest-future")]
                crate::pubsub::SubInterestReply::Aggregate { interest_id } => {
                    let interest_id = *interest_id;
                    let announced = match peers.subscribers.sub_interest_reply(&self.tables, &item)
                    {
                        Some((subscriber_id, keyexpr)) => {
                            sink.send_declare_subscriber_reply(subscriber_id, keyexpr, interest_id);
                            true
                        }
                        None => false,
                    };
                    // Recorded AFTER the emit and outside the borrow above, and
                    // only when the reply actually left (R2292).
                    #[cfg(feature = "declare-undeclare")]
                    if announced {
                        peers.subscribers.mark_aggregate_announced(interest_id);
                    }
                    let _ = announced;
                }
                #[cfg(all(feature = "interest-future", feature = "declare-undeclare"))]
                crate::pubsub::SubInterestReply::AggregateRetract { interest_id } => {
                    if let Some(decl_id) = peers
                        .subscribers
                        .take_aggregate_retract(&self.tables, *interest_id)
                    {
                        sink.send_undeclare_subscriber_reply(decl_id);
                    }
                }
            }
        }
        #[cfg(feature = "liveliness-token")]
        // Drained in place: the rows are the ones the peer's tables were made with, which a table
        // moved out would take with it.
        while let Some(item) = peers.token_answers.next_answer() {
            match item {
                crate::declare::local_token::DeclResponseItem::Token {
                    token_id,
                    interest_id,
                } => {
                    // A token unregistered between stage and drain is skipped;
                    // its chain's Final still terminates.
                    if let Some(keyexpr) = self.tables.held_tokens().keyexpr_for(token_id) {
                        sink.send_declare_token_reply(token_id, keyexpr, interest_id);
                    }
                }
                crate::declare::local_token::DeclResponseItem::Final { interest_id } => {
                    sink.send_declare_final_reply(interest_id)
                }
            }
        }
    }

    /// The liveliness gets that terminated, through `prune_liveliness_get_interest`.
    #[inline(never)]
    pub(crate) fn drain_get_prunes<S: LivelinessGetPrune, Q: RequesterTables>(
        &mut self,
        requesters: &mut Q,
        sink: &S,
    ) {
        #[cfg(feature = "liveliness-get")]
        requesters.drain_prunes(sink);
        #[cfg(not(feature = "liveliness-get"))]
        let _ = (requesters, sink);
    }
}

/// Whether a drain of what the dispatches staged has anything to send
/// ([`SlotObserverOf::flush_pending_replies`]): a reply a queryable staged, an answer to one of
/// the peer's interests, a terminated get's prune. Asked first, so a drain with nothing to send
/// opens no burst: closing one takes the lock of every conduit to send what it gathered, which
/// every received Push, drained after as every record is, would pay each time.
fn stages_replies<Q: RequesterTables, T: Storage>(peers: &PeerTables<T>, requesters: &Q) -> bool {
    #[allow(unused_mut)]
    let mut staged = false;
    #[cfg(feature = "query-queryable")]
    {
        staged |= !peers.replies.is_empty();
    }
    #[cfg(all(feature = "declare-subscriber", feature = "interest-answer"))]
    {
        staged |= peers.subscribers.has_staged_sub_interest_replies();
    }
    #[cfg(all(feature = "liveliness-token", feature = "interest-answer"))]
    {
        staged |= !peers.token_answers.is_empty();
    }
    #[cfg(feature = "liveliness-get")]
    {
        staged |= requesters.has_finalized();
    }
    let _ = (peers, requesters);
    staged
}

#[cfg(all(
    test,
    feature = "codec-frame",
    any(feature = "session-unicast", wz_group_frames),
    feature = "codec-push",
    feature = "codec-declare",
    feature = "pubsub-put",
    feature = "declare-subscriber"
))]
mod tests {
    //! The own-space witness of the slot fan (R311y740, carry N37): this fan is
    //! the edge every plane of a session reaches its two id spaces through, so a
    //! fan that handed over the peer table alone would type-check and silently
    //! restore the wrong-space read on every plane at once. The per-registry
    //! witnesses cannot see the edge; these drive it.
    use super::*;
    use crate::decl_sink::{BoxedDeclSink, DeclView};
    use crate::driver_loop::DriverLoopOutcome;
    use crate::locality::Locality;
    use crate::network_message::NetworkMessage;
    use crate::reply_sink::BoxedReplySink;
    use crate::sink::{BoxedSink, SampleView};
    use alloc::boxed::Box;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use alloc::vec::Vec;
    use std::sync::{Arc, Mutex};
    use wz_codecs::lent::{Wireexpr, WireexprNonlocal, WireexprVariant};
    use wz_session_core_test_support as fx;

    type Req = Requesters<BoxedReplySink, BoxedReplySink>;

    fn frame(messages: Vec<NetworkMessage>) -> DriverLoopOutcome {
        DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages,
            has_ext: false,
            extensions: Vec::new(),
        }
    }

    /// A Push naming id `mapping_id` with `M=0`: the id is in OUR space.
    fn push_own_alias(mapping_id: crate::wire_id::ExprId) -> crate::wire::PushOwned {
        use wz_codecs::lent::Push;
        Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                    id: mapping_id,
                    suffix_len: None,
                    suffix: None,
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// One observer with a subscriber on each of the two literals, a listener on
    /// the subscribers a peer declares, and a session whose PEER declared id 7 as
    /// `theirs/x`, absorbed through the ordinary inbound `DeclKexpr` path. The
    /// session's own space holds id 7 as `ours/x` when `own` is set. The
    /// collision is the discriminator: a fan handing over the peer's table alone
    /// would resolve a confident wrong keyexpr, not drop the frame.
    struct Fixture {
        observer: SlotObserver,
        peers: PeerTables,
        requesters: Req,
        ours: Arc<Mutex<Vec<String>>>,
        theirs: Arc<Mutex<Vec<String>>>,
        declared: Arc<Mutex<Vec<String>>>,
    }

    fn fixture(own: bool) -> Fixture {
        let mut observer = SlotObserver::new();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        if own {
            let mut space: hashbrown::HashMap<crate::wire_id::ExprId, String> =
                hashbrown::HashMap::new();
            space.insert(7, "ours/x".to_string());
            peers.subscribers.set_own_mapping_space(Arc::new(space));
        }
        let outcome = frame(vec![NetworkMessage::Declare(Box::new(
            fx::declare_envelope_decl_kexpr(fx::decl_kexpr(7, "theirs/x")),
        ))]);
        crate::driver_loop::deliver_frame(&outcome, |event| {
            observer.dispatch_event(&mut (), &mut peers, &mut requesters, event);
        });

        let mut record = |literal: &str| {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let into = seen.clone();
            observer
                .tables
                .subscribers
                .register_sink(
                    literal,
                    Locality::Any,
                    BoxedSink::new(move |s: &dyn SampleView| {
                        into.lock().unwrap().push(s.keyexpr().to_string());
                    }),
                )
                .expect("register");
            seen
        };
        let ours = record("ours/x");
        let theirs = record("theirs/x");
        let declared = Arc::new(Mutex::new(Vec::new()));
        let into = declared.clone();
        observer
            .remote_subscribers
            .on_subscriber_declared_sink(BoxedDeclSink::new(move |d: &dyn DeclView| {
                into.lock().unwrap().push(d.keyexpr().to_string());
            }))
            .expect("install");
        Fixture {
            observer,
            peers,
            requesters,
            ours,
            theirs,
            declared,
        }
    }

    /// Two sessions that number an alias from the same id each name their own keyexpr by it, in
    /// the form the build hands a frame's records in (lent, where every record is lent): the id is
    /// scoped by the session's own peer tables. The CONTROL is a third session that declared
    /// nothing, whose Push under the id reaches no subscriber. Turned red by a dispatch that
    /// resolves a record's alias through any table but the session's own.
    #[test]
    fn the_same_alias_id_from_two_sessions_names_two_keyexprs() {
        fn deliver(
            observer: &mut SlotObserver,
            peers: &mut PeerTables,
            requesters: &mut Req,
            messages: Vec<NetworkMessage>,
        ) {
            crate::driver_loop::deliver_frame(&frame(messages), |event| {
                observer.dispatch_event(&mut (), &mut *peers, &mut *requesters, event);
            });
        }
        let alias = |keyexpr: &str| {
            NetworkMessage::Declare(Box::new(fx::declare_envelope_decl_kexpr(fx::decl_kexpr(
                5, keyexpr,
            ))))
        };
        let push = || {
            NetworkMessage::Push(Box::new(
                crate::push_build::build_push_aliased(5, None, b"v").expect("build the push"),
            ))
        };
        let mut observer = SlotObserver::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        for literal in ["a/side", "b/side"] {
            let into = seen.clone();
            observer
                .tables
                .subscribers
                .register_sink(
                    literal,
                    Locality::Any,
                    BoxedSink::new(move |s: &dyn SampleView| {
                        into.lock().unwrap().push(s.keyexpr().to_string());
                    }),
                )
                .expect("register");
        }
        let (mut a, mut b, mut c) = (PeerTables::new(), PeerTables::new(), PeerTables::new());
        let (mut ra, mut rb, mut rc) = (Req::new(), Req::new(), Req::new());
        deliver(&mut observer, &mut a, &mut ra, vec![alias("a/side")]);
        deliver(&mut observer, &mut b, &mut rb, vec![alias("b/side")]);
        deliver(&mut observer, &mut a, &mut ra, vec![push()]);
        deliver(&mut observer, &mut b, &mut rb, vec![push()]);
        assert_eq!(
            *seen.lock().unwrap(),
            vec!["a/side".to_string(), "b/side".to_string()],
            "id 5 means a/side in session A and b/side in session B"
        );
        deliver(&mut observer, &mut c, &mut rc, vec![push()]);
        assert_eq!(seen.lock().unwrap().len(), 2, "no alias, no delivery");
    }

    /// A Push on the literal key `key`.
    fn push_literal(key: &str) -> crate::wire::PushOwned {
        use wz_codecs::lent::{Push, WireexprLocal};
        Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprLocal(WireexprLocal {
                    id: 0,
                    suffix_len: Some(key.len() as u64),
                    suffix: Some(sce_forge_runtime::codec::Bounded::new(key).unwrap()),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap()
    }

    /// The slot fan delivers a peer's Push to an observer whose subscriptions are kept in the
    /// session's one table set as it does to a subscriber table: the matching key once, another
    /// key not at all.
    #[test]
    fn the_slot_fan_delivers_a_peers_push_to_a_table_set() {
        use crate::session_tables::KeyForm;
        let mut observer = SlotObserverOf::<super::lent_tests::TableSinks>::new();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let into = seen.clone();
        observer
            .tables
            .declare_subscriber(
                "topic/a",
                Locality::Any,
                KeyForm::default(),
                BoxedSink::new(move |s: &dyn SampleView| {
                    into.lock().unwrap().push(s.keyexpr().to_string());
                }),
            )
            .expect("a table of the build's bound has room");
        let outcome = frame(vec![
            NetworkMessage::Push(Box::new(push_literal("topic/a"))),
            NetworkMessage::Push(Box::new(push_literal("topic/b"))),
        ]);
        crate::driver_loop::deliver_frame(&outcome, |event| {
            observer.dispatch_event(&mut (), &mut peers, &mut requesters, event);
        });
        assert_eq!(*seen.lock().unwrap(), vec!["topic/a".to_string()]);
    }

    /// The fan says how many of a frame's Pushes no subscription took: one on a key nobody
    /// subscribed to, and one named by an id the peer never declared, which is dropped before
    /// any match; the Push a subscription took is not among them, and a frame of no Push says
    /// none.
    #[test]
    fn the_slot_fan_says_how_many_pushes_no_subscription_took() {
        use crate::session_tables::KeyForm;
        use wz_codecs::lent::{Push, WireexprLocal};
        let mut observer = SlotObserverOf::<super::lent_tests::TableSinks>::new();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let into = seen.clone();
        observer
            .tables
            .declare_subscriber(
                "topic/a",
                Locality::Any,
                KeyForm::default(),
                BoxedSink::new(move |s: &dyn SampleView| {
                    into.lock().unwrap().push(s.keyexpr().to_string());
                }),
            )
            .expect("a table of the build's bound has room");
        let undeclared = Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprLocal(WireexprLocal {
                    id: 9,
                    suffix_len: None,
                    suffix: None,
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        let outcome = frame(vec![
            NetworkMessage::Push(Box::new(push_literal("topic/a"))),
            NetworkMessage::Push(Box::new(push_literal("topic/b"))),
            NetworkMessage::Push(Box::new(undeclared)),
        ]);
        let mut untaken = 0;
        crate::driver_loop::deliver_frame(&outcome, |event| {
            untaken += observer.dispatch_event(&mut (), &mut peers, &mut requesters, event);
        });
        assert_eq!(*seen.lock().unwrap(), vec!["topic/a".to_string()]);
        assert_eq!(untaken, 2, "the unmatched key and the undeclared id");
        let mut untaken = 0;
        crate::driver_loop::deliver_frame(&frame(vec![]), |event| {
            untaken += observer.dispatch_event(&mut (), &mut peers, &mut requesters, event);
        });
        assert_eq!(untaken, 0, "a frame of no Push");
    }

    /// A session that asks nothing holds its requesters as [`NoRequesters`], of no size, and the
    /// fan delivers a peer's Push beside them as it does beside real ones: the matching key once,
    /// another key not at all. Nothing is then staged for a drain to send.
    #[test]
    fn the_slot_fan_delivers_a_peers_push_beside_no_requesters() {
        use crate::session_tables::KeyForm;
        assert_eq!(core::mem::size_of::<NoRequesters>(), 0);
        let mut observer = SlotObserverOf::<super::lent_tests::TableSinks>::new();
        let mut peers = PeerTables::new();
        let mut requesters = NoRequesters;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let into = seen.clone();
        observer
            .tables
            .declare_subscriber(
                "topic/a",
                Locality::Any,
                KeyForm::default(),
                BoxedSink::new(move |s: &dyn SampleView| {
                    into.lock().unwrap().push(s.keyexpr().to_string());
                }),
            )
            .expect("a table of the build's bound has room");
        let outcome = frame(vec![
            NetworkMessage::Push(Box::new(push_literal("topic/a"))),
            NetworkMessage::Push(Box::new(push_literal("topic/b"))),
        ]);
        crate::driver_loop::deliver_frame(&outcome, |event| {
            observer.dispatch_event(&mut (), &mut peers, &mut requesters, event);
        });
        assert_eq!(*seen.lock().unwrap(), vec!["topic/a".to_string()]);
        assert!(!stages_replies(&peers, &requesters));
    }

    /// A delivery context that records the handle of each row it is handed and calls no row.
    #[derive(Default)]
    struct HandleLog(Vec<crate::session_tables::SubscriberHandle>);

    impl SampleDelivery<BoxedSink, crate::session_tables::SubscriberHandle> for HandleLog {
        fn deliver(
            &mut self,
            id: crate::session_tables::SubscriberHandle,
            _row: crate::sink::RowAccess<'_, BoxedSink>,
            _sample: &dyn SampleView,
            _turn: crate::sink::FanOut,
        ) {
            self.0.push(id);
        }
    }

    /// The tables of these tests hold no liveliness subscriber: a row of no value is never told.
    impl
        crate::declare::liveliness_subscriber::LivelinessDelivered<
            HandleLog,
            crate::session_tables::LivelinessSubscriberHandle,
        > for NoSink
    {
        fn tell(
            _cx: &mut HandleLog,
            _id: crate::session_tables::LivelinessSubscriberHandle,
            row: crate::sink::RowAccess<'_, NoSink>,
            _sample: crate::declare::liveliness_sample::LivelinessSample<'_>,
        ) {
            match *row.row() {}
        }
    }

    /// The tables of these tests hold no queryable: a row of no value is never asked.
    #[cfg(feature = "query-queryable")]
    impl crate::query::QueryDelivered<HandleLog, crate::session_tables::QueryableHandle> for NoSink {
        fn ask(
            _cx: &mut HandleLog,
            _id: crate::session_tables::QueryableHandle,
            row: crate::sink::RowAccess<'_, NoSink>,
            _query: &crate::query_sink::ProvenQuery<'_>,
            _responder: &mut crate::query::QueryResponder<'_>,
        ) {
            match *row.row() {}
        }
    }

    /// Subscriptions kept in the session's one table set, delivered through a [`HandleLog`].
    struct LoggedTableSinks;

    impl ObserverSinks for LoggedTableSinks {
        type Subscriber = BoxedSink;
        type SubscriberId = crate::session_tables::SubscriberHandle;
        type QueryableId = crate::session_tables::QueryableHandle;
        type LivelinessSubscriberId = crate::session_tables::LivelinessSubscriberHandle;
        type Delivery = HandleLog;
        type Tables<P: Storage> = SessionTables<super::lent_tests::BoxedRows, P>;
        type Queryable = NoSink;
        type LivelinessSubscriber = NoSink;
        type Declared = NoSink;
        type Undeclared = NoSink;
    }

    /// The slot fan delivers a peer's Push through the context it is handed, naming the row it
    /// matched by its handle, and the row's own sink is not called by the fan: the matching key
    /// once, another key not at all.
    #[test]
    fn the_slot_fan_delivers_through_the_context_it_is_handed() {
        use crate::session_tables::KeyForm;
        let mut observer = SlotObserverOf::<LoggedTableSinks>::new();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        let called = Arc::new(Mutex::new(0usize));
        let into = called.clone();
        let reached = observer
            .tables
            .declare_subscriber(
                "topic/a",
                Locality::Any,
                KeyForm::default(),
                BoxedSink::new(move |_s: &dyn SampleView| {
                    *into.lock().unwrap() += 1;
                }),
            )
            .expect("a table of the build's bound has room");
        let outcome = frame(vec![
            NetworkMessage::Push(Box::new(push_literal("topic/a"))),
            NetworkMessage::Push(Box::new(push_literal("topic/b"))),
        ]);
        let mut log = HandleLog::default();
        crate::driver_loop::deliver_frame(&outcome, |event| {
            observer.dispatch_event(&mut log, &mut peers, &mut requesters, event);
        });
        assert_eq!(log.0, vec![reached.handle]);
        assert_eq!(
            *called.lock().unwrap(),
            0,
            "the context delivers, not the row"
        );
    }

    /// A lent Declare reaches the listeners on what the peer declares through the record fan, which
    /// hands it by its kind: the subscriber the peer declared is told once. Turned red by a fan
    /// whose Declare arm (`SlotObserverOf::planes_of_record`) reaches no declaration plane.
    #[cfg(feature = "rx-control")]
    #[test]
    fn the_record_fan_hands_a_declare_to_the_declaration_planes_by_its_kind() {
        use sce_forge_runtime::codec::SceCursor;
        let mut f = fixture(false);
        let wire = crate::declare_build::build_declare_subscriber(9, 0, Some("home/sub"))
            .expect("build")
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let declare = wz_codecs::declare::DeclareView::decode(&mut SceCursor::new(&wire))
            .expect("it decodes");
        let record = crate::driver_loop::InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Declare(&declare),
            true,
            0,
            crate::qos::Priority::DEFAULT,
        );
        f.observer.dispatch_record_among(
            &mut (),
            &mut f.peers,
            &mut f.requesters,
            &record,
            &NoOtherPeers,
            TakenAhead::default(),
        );
        assert_eq!(
            *f.declared.lock().unwrap(),
            vec!["home/sub".to_string()],
            "the peer's subscriber is told once"
        );
    }

    /// The record fan that leaves a Push's sample to its caller still takes a control record's
    /// subscribers' side: the alias a lent `DeclKexpr` binds there resolves a later Push the whole
    /// fan delivers, and the context is handed no sample of the record. Turned red by a fan that
    /// leaves the subscribers' control side out (`SubscriberPeer::take_control_of_record`), which
    /// leaves the later Push unresolved.
    #[cfg(feature = "rx-control")]
    #[test]
    fn the_record_fan_but_samples_binds_the_aliases_and_delivers_no_sample() {
        use crate::session_tables::KeyForm;
        use wz_codecs::lent::{Push, WireexprLocal};
        let mut observer = SlotObserverOf::<LoggedTableSinks>::new();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        let reached = observer
            .tables
            .declare_subscriber(
                "topic/a",
                Locality::Any,
                KeyForm::default(),
                BoxedSink::new(|_s: &dyn SampleView| {}),
            )
            .expect("a table of the build's bound has room");
        let declare = wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(
                wz_codecs::lent::DeclKexpr {
                    id: 7,
                    keyexpr: Wireexpr {
                        body: WireexprVariant::WireexprLocal(WireexprLocal {
                            id: 0,
                            suffix_len: Some(7),
                            suffix: Some(
                                sce_forge_runtime::codec::Bounded::new("topic/a").unwrap(),
                            ),
                        }),
                    },
                    ..Default::default()
                },
            ),
            ..Default::default()
        }
        .encode_to_vec();
        let declare = wz_codecs::declare::DeclareView::decode(
            &mut sce_forge_runtime::codec::SceCursor::new(&declare),
        )
        .expect("it decodes");
        let record = crate::driver_loop::InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Declare(&declare),
            true,
            0,
            crate::qos::Priority::DEFAULT,
        );
        let mut log = HandleLog::default();
        observer.dispatch_record_but_samples(
            &mut log,
            &mut peers,
            &mut requesters,
            &record,
            &NoOtherPeers,
            TakenAhead::default(),
        );
        assert!(
            log.0.is_empty(),
            "no sample of the record reaches the context"
        );
        let aliased = Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprLocal(WireexprLocal {
                    id: 7,
                    suffix_len: None,
                    suffix: None,
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        let outcome = frame(vec![NetworkMessage::Push(Box::new(aliased))]);
        crate::driver_loop::deliver_frame(&outcome, |event| {
            observer.dispatch_event(&mut log, &mut peers, &mut requesters, event);
        });
        assert_eq!(
            log.0,
            vec![reached.handle],
            "the alias the fan bound resolves the next Push"
        );
    }

    /// The row of a queryable these tests declare: a callback the tables call only while they are
    /// held, which only a context asks.
    #[cfg(all(
        feature = "alloc",
        any(feature = "query-queryable", feature = "liveliness-subscriber")
    ))]
    #[derive(Debug)]
    struct AskedRow;

    #[cfg(all(
        feature = "alloc",
        any(feature = "query-queryable", feature = "liveliness-subscriber")
    ))]
    impl crate::row_callback::RowCallback for AskedRow {
        type Call = core::convert::Infallible;
        const READS_ROW_IN_PLACE: bool = false;
        fn begin(&self) -> Option<core::convert::Infallible> {
            None
        }
        unsafe fn end(call: core::convert::Infallible) -> bool {
            match call {}
        }
        fn retire(&self) -> bool {
            true
        }
        fn drained(&self) -> bool {
            true
        }
    }

    /// The callbacks of a table set whose queryables a context asks: boxed closures for the
    /// subscribers, an [`AskedRow`] for each queryable.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    enum AskedRows {}

    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    impl RowCallbacks for AskedRows {
        type Subscriber = BoxedSink;
        type Queryable = AskedRow;
        type LivelinessSubscriber = NoSink;
        type Matching = NoSink;
        type Reply = NoSink;
        type QueryablePresence = crate::session_tables::Present;
        type LivelinessPresence = crate::session_tables::Present;
        type FilterPresence = crate::session_tables::Present;
        type GetPresence = crate::session_tables::Present;
    }

    /// The callbacks of a table set whose queryables hold no callback.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    enum UnitRows {}

    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    impl RowCallbacks for UnitRows {
        type Subscriber = BoxedSink;
        type Queryable = ();
        type LivelinessSubscriber = NoSink;
        type Matching = NoSink;
        type Reply = NoSink;
        type QueryablePresence = crate::session_tables::Present;
        type LivelinessPresence = crate::session_tables::Present;
        type FilterPresence = crate::session_tables::Present;
        type GetPresence = crate::session_tables::Present;
    }

    /// A delivery context that records the handle of each queryable row it is asked through and
    /// answers nothing.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    #[derive(Default)]
    struct QueryLog(Vec<crate::session_tables::QueryableHandle>);

    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    impl SampleDelivery<BoxedSink, crate::session_tables::SubscriberHandle> for QueryLog {
        fn deliver(
            &mut self,
            _id: crate::session_tables::SubscriberHandle,
            _row: crate::sink::RowAccess<'_, BoxedSink>,
            _sample: &dyn SampleView,
            _turn: crate::sink::FanOut,
        ) {
        }
    }

    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    impl crate::query::QueryDelivered<QueryLog, crate::session_tables::QueryableHandle> for AskedRow {
        fn ask(
            cx: &mut QueryLog,
            id: crate::session_tables::QueryableHandle,
            _row: crate::sink::RowAccess<'_, AskedRow>,
            _query: &crate::query_sink::ProvenQuery<'_>,
            _responder: &mut crate::query::QueryResponder<'_>,
        ) {
            cx.0.push(id);
        }
    }

    /// The tables of these tests hold no liveliness subscriber: a row of no value is never told.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    impl
        crate::declare::liveliness_subscriber::LivelinessDelivered<
            QueryLog,
            crate::session_tables::LivelinessSubscriberHandle,
        > for NoSink
    {
        fn tell(
            _cx: &mut QueryLog,
            _id: crate::session_tables::LivelinessSubscriberHandle,
            row: crate::sink::RowAccess<'_, NoSink>,
            _sample: crate::declare::liveliness_sample::LivelinessSample<'_>,
        ) {
            match *row.row() {}
        }
    }

    /// Queryables kept in the session's one table set, asked through a [`QueryLog`].
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    struct QuerySinks;

    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    impl ObserverSinks for QuerySinks {
        type Subscriber = BoxedSink;
        type SubscriberId = crate::session_tables::SubscriberHandle;
        type QueryableId = crate::session_tables::QueryableHandle;
        type LivelinessSubscriberId = crate::session_tables::LivelinessSubscriberHandle;
        type Delivery = QueryLog;
        type Tables<P: Storage> = SessionTables<AskedRows, P>;
        type Queryable = AskedRow;
        type LivelinessSubscriber = NoSink;
        type Declared = NoSink;
        type Undeclared = NoSink;
    }

    /// Queryables of no callback kept in the session's one table set, with the same context: the
    /// sink set names them with no delivery of its own for them.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    struct UnitSinks;

    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    impl ObserverSinks for UnitSinks {
        type Subscriber = BoxedSink;
        type SubscriberId = crate::session_tables::SubscriberHandle;
        type QueryableId = crate::session_tables::QueryableHandle;
        type LivelinessSubscriberId = crate::session_tables::LivelinessSubscriberHandle;
        type Delivery = QueryLog;
        type Tables<P: Storage> = SessionTables<UnitRows, P>;
        type Queryable = ();
        type LivelinessSubscriber = NoSink;
        type Declared = NoSink;
        type Undeclared = NoSink;
    }

    /// A frame of one peer query on `q/a`.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    fn query_frame() -> DriverLoopOutcome {
        let request = crate::request_build::build_request_query(
            1,
            crate::wire_key::WireKey::literal("q/a").expect("a literal key"),
        )
        .expect("the request builds");
        frame(vec![NetworkMessage::Request(Box::new(request))])
    }

    /// The slot fan asks a table set's queryable a peer's query reaches through the context it is
    /// handed, naming the row by its handle, and owes the query its Final: the matching key's row
    /// once, the other row not at all.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    #[test]
    fn the_slot_fan_asks_a_queryable_through_the_context_it_is_handed() {
        use crate::session_tables::KeyForm;
        let mut observer = SlotObserverOf::<QuerySinks>::new();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        let asked = observer
            .tables
            .declare_queryable("q/a", Locality::Any, false, KeyForm::default(), AskedRow)
            .expect("a table of the build's bound has room");
        observer
            .tables
            .declare_queryable(
                "q/other",
                Locality::Any,
                false,
                KeyForm::default(),
                AskedRow,
            )
            .expect("a table of the build's bound has room");
        let mut log = QueryLog::default();
        crate::driver_loop::deliver_frame(&query_frame(), |event| {
            observer.dispatch_event(&mut log, &mut peers, &mut requesters, event);
        });
        assert_eq!(log.0, vec![asked.handle]);
        assert!(
            !peers.finals.is_empty(),
            "the routed query is owed its Final"
        );
    }

    /// The planes beside the subscribers' side of a frame leave a peer's query to a caller that
    /// handed it to the queryables itself (`TakenAhead::queries`): no row is asked and no Final
    /// is owed. A caller that did not have it dispatched there, its row asked and its Final owed,
    /// as the whole fan does. Turned red by a queries' plane that runs for a query the caller took,
    /// or one that skips a query it did not.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    #[test]
    fn the_planes_beside_the_subscribers_leave_a_query_the_caller_took() {
        use crate::session_tables::KeyForm;
        for taken in [false, true] {
            let mut observer = SlotObserverOf::<QuerySinks>::new();
            let mut peers = PeerTables::new();
            let mut requesters = Req::new();
            let asked = observer
                .tables
                .declare_queryable("q/a", Locality::Any, false, KeyForm::default(), AskedRow)
                .expect("a table of the build's bound has room");
            let mut log = QueryLog::default();
            crate::driver_loop::deliver_frame(&query_frame(), |event| {
                observer.dispatch_event_beside_subscribers(
                    &mut log,
                    &mut peers,
                    &mut requesters,
                    event,
                    &NoOtherPeers,
                    TakenAhead {
                        queries: taken,
                        tokens: false,
                        declares: false,
                    },
                )
            });
            if taken {
                assert!(
                    log.0.is_empty(),
                    "a query the caller took is asked of no row"
                );
                assert!(peers.finals.is_empty(), "its Final is the caller's to owe");
            } else {
                assert_eq!(
                    log.0,
                    vec![asked.handle],
                    "a query no caller took is dispatched"
                );
                assert!(
                    !peers.finals.is_empty(),
                    "the routed query is owed its Final"
                );
            }
        }
    }

    /// The whole fan leaves a peer's query to a caller that handed it to the queryables itself
    /// (`TakenAhead::queries`), as the planes beside the subscribers do: no row is asked and no
    /// Final is owed. The CONTROL is a caller that did not, its row asked and its Final owed. Turned red by
    /// a whole fan that runs the queries' plane for a query the caller took.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    #[test]
    fn the_whole_fan_leaves_a_query_the_caller_took() {
        use crate::session_tables::KeyForm;
        for taken in [false, true] {
            let mut observer = SlotObserverOf::<QuerySinks>::new();
            let mut peers = PeerTables::new();
            let mut requesters = Req::new();
            let asked = observer
                .tables
                .declare_queryable("q/a", Locality::Any, false, KeyForm::default(), AskedRow)
                .expect("a table of the build's bound has room");
            let mut log = QueryLog::default();
            crate::driver_loop::deliver_frame(&query_frame(), |event| {
                observer.dispatch_event_among(
                    &mut log,
                    &mut peers,
                    &mut requesters,
                    event,
                    &NoOtherPeers,
                    TakenAhead {
                        queries: taken,
                        tokens: false,
                        declares: false,
                    },
                );
            });
            if taken {
                assert!(
                    log.0.is_empty(),
                    "a query the caller took is asked of no row"
                );
                assert!(peers.finals.is_empty(), "its Final is the caller's to owe");
            } else {
                assert_eq!(
                    log.0,
                    vec![asked.handle],
                    "CONTROL: the query is dispatched"
                );
                assert!(!peers.finals.is_empty(), "CONTROL: its Final is owed");
            }
        }
    }

    /// A row that holds no queryable is asked nothing, whatever context the sink set names: the
    /// query still reaches it and is owed its Final, and the context records no row.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    #[test]
    fn a_row_of_no_queryable_is_asked_nothing_whatever_the_context() {
        use crate::session_tables::KeyForm;
        let mut observer = SlotObserverOf::<UnitSinks>::new();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        observer
            .tables
            .declare_queryable("q/a", Locality::Any, false, KeyForm::default(), ())
            .expect("a table of the build's bound has room");
        let mut log = QueryLog::default();
        crate::driver_loop::deliver_frame(&query_frame(), |event| {
            observer.dispatch_event(&mut log, &mut peers, &mut requesters, event);
        });
        assert!(log.0.is_empty(), "no row of no queryable is recorded");
        assert!(
            !peers.finals.is_empty(),
            "the routed query is owed its Final"
        );
    }

    /// The callbacks of a table set whose liveliness subscribers a context tells: an [`AskedRow`]
    /// for each.
    #[cfg(all(feature = "liveliness-subscriber", feature = "alloc"))]
    enum TokenRows {}

    #[cfg(all(feature = "liveliness-subscriber", feature = "alloc"))]
    impl RowCallbacks for TokenRows {
        type Subscriber = BoxedSink;
        type Queryable = NoSink;
        type LivelinessSubscriber = AskedRow;
        type Matching = NoSink;
        type Reply = NoSink;
        type QueryablePresence = crate::session_tables::Present;
        type LivelinessPresence = crate::session_tables::Present;
        type FilterPresence = crate::session_tables::Present;
        type GetPresence = crate::session_tables::Present;
    }

    /// A delivery context that records the handle of each liveliness subscriber's row it is told
    /// through, and what it was told.
    #[cfg(all(feature = "liveliness-subscriber", feature = "alloc"))]
    #[derive(Default)]
    struct TokenLog(
        Vec<(
            crate::session_tables::LivelinessSubscriberHandle,
            crate::declare::liveliness_sample::LivelinessSampleKind,
        )>,
    );

    #[cfg(all(feature = "liveliness-subscriber", feature = "alloc"))]
    impl SampleDelivery<BoxedSink, crate::session_tables::SubscriberHandle> for TokenLog {
        fn deliver(
            &mut self,
            _id: crate::session_tables::SubscriberHandle,
            _row: crate::sink::RowAccess<'_, BoxedSink>,
            _sample: &dyn SampleView,
            _turn: crate::sink::FanOut,
        ) {
        }
    }

    #[cfg(all(
        feature = "liveliness-subscriber",
        feature = "alloc",
        feature = "query-queryable"
    ))]
    impl crate::query::QueryDelivered<TokenLog, crate::session_tables::QueryableHandle> for NoSink {
        fn ask(
            _cx: &mut TokenLog,
            _id: crate::session_tables::QueryableHandle,
            row: crate::sink::RowAccess<'_, NoSink>,
            _query: &crate::query_sink::ProvenQuery<'_>,
            _responder: &mut crate::query::QueryResponder<'_>,
        ) {
            match *row.row() {}
        }
    }

    #[cfg(all(feature = "liveliness-subscriber", feature = "alloc"))]
    impl
        crate::declare::liveliness_subscriber::LivelinessDelivered<
            TokenLog,
            crate::session_tables::LivelinessSubscriberHandle,
        > for AskedRow
    {
        fn tell(
            cx: &mut TokenLog,
            id: crate::session_tables::LivelinessSubscriberHandle,
            _row: crate::sink::RowAccess<'_, AskedRow>,
            sample: crate::declare::liveliness_sample::LivelinessSample<'_>,
        ) {
            cx.0.push((id, sample.kind));
        }
    }

    /// Liveliness subscribers kept in the session's one table set, told through a [`TokenLog`].
    #[cfg(all(feature = "liveliness-subscriber", feature = "alloc"))]
    struct TokenSinks;

    #[cfg(all(feature = "liveliness-subscriber", feature = "alloc"))]
    impl ObserverSinks for TokenSinks {
        type Subscriber = BoxedSink;
        type SubscriberId = crate::session_tables::SubscriberHandle;
        type QueryableId = crate::session_tables::QueryableHandle;
        type LivelinessSubscriberId = crate::session_tables::LivelinessSubscriberHandle;
        type Delivery = TokenLog;
        type Tables<P: Storage> = SessionTables<TokenRows, P>;
        type Queryable = NoSink;
        type LivelinessSubscriber = AskedRow;
        type Declared = NoSink;
        type Undeclared = NoSink;
    }

    /// The slot fan tells a table set's liveliness subscriber a peer's token reaches through the
    /// context it is handed, naming the row by its handle: the token's `Put` to the subscriber on
    /// its key and to no other, and the link's loss as a `Delete` through the same context.
    #[cfg(all(feature = "liveliness-subscriber", feature = "alloc"))]
    #[test]
    fn the_slot_fan_tells_a_liveliness_subscriber_through_the_context_it_is_handed() {
        use crate::declare::liveliness_sample::LivelinessSampleKind;
        use crate::session_tables::KeyForm;
        let mut observer = SlotObserverOf::<TokenSinks>::new();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        let told = observer
            .tables
            .declare_liveliness_subscriber("t/a", false, KeyForm::default(), AskedRow)
            .expect("a table of the build's bound has room");
        observer
            .tables
            .declare_liveliness_subscriber("t/other", false, KeyForm::default(), AskedRow)
            .expect("a table of the build's bound has room");
        let outcome = frame(vec![NetworkMessage::Declare(Box::new(
            fx::declare_envelope_decl_token(fx::decl_token(5, 0, Some("t/a"))),
        ))]);
        let mut log = TokenLog::default();
        crate::driver_loop::deliver_frame(&outcome, |event| {
            observer.dispatch_event(&mut log, &mut peers, &mut requesters, event);
        });
        assert_eq!(log.0, vec![(told.handle, LivelinessSampleKind::Put)]);
        assert_eq!(
            observer.flush_liveliness_on_link_loss(&mut log, &mut peers),
            1
        );
        assert_eq!(
            log.0,
            vec![
                (told.handle, LivelinessSampleKind::Put),
                (told.handle, LivelinessSampleKind::Delete)
            ]
        );
    }

    /// One application half dispatched with two faces' tables retracts, at one face's link loss,
    /// the tokens that face's peer declared and no other: the other face's token is retracted at
    /// its own loss. What a half shared by several faces relies on, since a face that goes may
    /// flush only what came in on it. Red on a flush that retracts tokens the half holds for every
    /// face, where the first flush would tell both `Delete`s and the second none.
    #[cfg(all(feature = "liveliness-subscriber", feature = "alloc"))]
    #[test]
    fn a_link_loss_retracts_the_tokens_of_its_own_face_alone() {
        use crate::declare::liveliness_sample::LivelinessSampleKind;
        use crate::session_tables::KeyForm;
        let mut observer = SlotObserverOf::<TokenSinks>::new();
        let (mut first, mut second) = (PeerTables::new(), PeerTables::new());
        let mut requesters = Req::new();
        let on_a = observer
            .tables
            .declare_liveliness_subscriber("t/a", false, KeyForm::default(), AskedRow)
            .expect("a table of the build's bound has room");
        let on_b = observer
            .tables
            .declare_liveliness_subscriber("t/b", false, KeyForm::default(), AskedRow)
            .expect("a table of the build's bound has room");
        let token = |id: u64, key: &str| {
            frame(vec![NetworkMessage::Declare(Box::new(
                fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some(key))),
            ))])
        };
        let mut log = TokenLog::default();
        crate::driver_loop::deliver_frame(&token(5, "t/a"), |event| {
            observer.dispatch_event(&mut log, &mut first, &mut requesters, event);
        });
        crate::driver_loop::deliver_frame(&token(5, "t/b"), |event| {
            observer.dispatch_event(&mut log, &mut second, &mut requesters, event);
        });
        log.0.clear();
        assert_eq!(
            observer.flush_liveliness_on_link_loss(&mut log, &mut first),
            1
        );
        assert_eq!(log.0, vec![(on_a.handle, LivelinessSampleKind::Delete)]);
        assert_eq!(
            observer.flush_liveliness_on_link_loss(&mut log, &mut second),
            1
        );
        assert_eq!(
            log.0,
            vec![
                (on_a.handle, LivelinessSampleKind::Delete),
                (on_b.handle, LivelinessSampleKind::Delete)
            ]
        );
    }

    /// One application half dispatched with two faces' tables, each face's peer holding a token on
    /// the same key, tells the key's `Put` once and holds the key present until both have gone:
    /// the first face's loss tells nothing and the second's the one `Delete`, as zenoh's token on
    /// a key is present while any face holds it. Red on a half that tells each face's token as it
    /// comes (`TokenHolders::count` answering `true` for every news), which tells two `Put`s and
    /// a `Delete` at the first loss.
    #[cfg(all(
        feature = "liveliness-subscriber",
        feature = "alloc",
        feature = "shared-application-half"
    ))]
    #[test]
    fn a_key_two_faces_hold_is_present_until_the_last_of_them_goes() {
        use crate::declare::liveliness_sample::LivelinessSampleKind;
        use crate::session_tables::KeyForm;
        let mut observer = SlotObserverOf::<TokenSinks>::new();
        let (mut first, mut second) = (PeerTables::new(), PeerTables::new());
        let mut requesters = Req::new();
        let on_a = observer
            .tables
            .declare_liveliness_subscriber("t/a", false, KeyForm::default(), AskedRow)
            .expect("a table of the build's bound has room");
        let token = |id: u64| {
            frame(vec![NetworkMessage::Declare(Box::new(
                fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some("t/a"))),
            ))])
        };
        let mut log = TokenLog::default();
        crate::driver_loop::deliver_frame(&token(5), |event| {
            observer.dispatch_event(&mut log, &mut first, &mut requesters, event);
        });
        crate::driver_loop::deliver_frame(&token(9), |event| {
            observer.dispatch_event(&mut log, &mut second, &mut requesters, event);
        });
        assert_eq!(
            log.0,
            vec![(on_a.handle, LivelinessSampleKind::Put)],
            "the second face's token on a key already present tells nothing"
        );
        assert_eq!(
            observer.flush_liveliness_on_link_loss(&mut log, &mut first),
            1
        );
        assert_eq!(
            log.0,
            vec![(on_a.handle, LivelinessSampleKind::Put)],
            "the second face still holds the key"
        );
        assert_eq!(
            observer.flush_liveliness_on_link_loss(&mut log, &mut second),
            1
        );
        assert_eq!(
            log.0,
            vec![
                (on_a.handle, LivelinessSampleKind::Put),
                (on_a.handle, LivelinessSampleKind::Delete)
            ]
        );
    }

    /// The same key held by two faces is retracted by the last `UndeclToken`, not the first: a
    /// peer's retraction while another face holds the key tells nothing. Red on a retraction told
    /// whatever the other holders (`Holding::Lost` counted as the key's last holder each time).
    #[cfg(all(
        feature = "liveliness-subscriber",
        feature = "alloc",
        feature = "shared-application-half"
    ))]
    #[test]
    fn a_key_two_faces_hold_is_retracted_by_the_last_undeclaration() {
        use crate::declare::liveliness_sample::LivelinessSampleKind;
        use crate::session_tables::KeyForm;
        let mut observer = SlotObserverOf::<TokenSinks>::new();
        let (mut first, mut second) = (PeerTables::new(), PeerTables::new());
        let mut requesters = Req::new();
        let on_a = observer
            .tables
            .declare_liveliness_subscriber("t/a", false, KeyForm::default(), AskedRow)
            .expect("a table of the build's bound has room");
        let declare = |id: u64| {
            frame(vec![NetworkMessage::Declare(Box::new(
                fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some("t/a"))),
            ))])
        };
        let undeclare = |id: u64| {
            frame(vec![NetworkMessage::Declare(Box::new(
                fx::declare_envelope_undecl_token(fx::undecl_token(id)),
            ))])
        };
        let mut log = TokenLog::default();
        let mut on = |peers: &mut PeerTables, outcome: &DriverLoopOutcome| {
            crate::driver_loop::deliver_frame(outcome, |event| {
                observer.dispatch_event(&mut log, &mut *peers, &mut requesters, event);
            });
        };
        on(&mut first, &declare(5));
        on(&mut second, &declare(9));
        on(&mut first, &undeclare(5));
        on(&mut second, &undeclare(9));
        assert_eq!(
            log.0,
            vec![
                (on_a.handle, LivelinessSampleKind::Put),
                (on_a.handle, LivelinessSampleKind::Delete)
            ]
        );
    }

    /// Where no half is shared each peer's token is told as it comes: two faces' tokens on one key
    /// tell a `Put` each and the first loss its `Delete`, the behaviour of a half one face uses.
    /// Red on a build that counts holders without the feature.
    #[cfg(all(
        feature = "liveliness-subscriber",
        feature = "alloc",
        not(feature = "shared-application-half")
    ))]
    #[test]
    fn without_a_shared_half_each_faces_token_is_told_as_it_comes() {
        use crate::declare::liveliness_sample::LivelinessSampleKind;
        use crate::session_tables::KeyForm;
        let mut observer = SlotObserverOf::<TokenSinks>::new();
        let (mut first, mut second) = (PeerTables::new(), PeerTables::new());
        let mut requesters = Req::new();
        let on_a = observer
            .tables
            .declare_liveliness_subscriber("t/a", false, KeyForm::default(), AskedRow)
            .expect("a table of the build's bound has room");
        let token = |id: u64| {
            frame(vec![NetworkMessage::Declare(Box::new(
                fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some("t/a"))),
            ))])
        };
        let mut log = TokenLog::default();
        crate::driver_loop::deliver_frame(&token(5), |event| {
            observer.dispatch_event(&mut log, &mut first, &mut requesters, event);
        });
        crate::driver_loop::deliver_frame(&token(9), |event| {
            observer.dispatch_event(&mut log, &mut second, &mut requesters, event);
        });
        observer.flush_liveliness_on_link_loss(&mut log, &mut first);
        assert_eq!(
            log.0,
            vec![
                (on_a.handle, LivelinessSampleKind::Put),
                (on_a.handle, LivelinessSampleKind::Put),
                (on_a.handle, LivelinessSampleKind::Delete)
            ]
        );
    }

    /// The count of a key's holders, read by a row that admits every face: the first holder and
    /// the last are told, the ones between are not; a holder the count never saw is told as one
    /// peer's table tells it; a retraction of a token no table held is told only while no face
    /// holds its key. Each assertion is red on the arm of `TokenHolders::tells` it names
    /// answering the other way.
    #[cfg(all(feature = "liveliness-subscriber", feature = "shared-application-half"))]
    #[test]
    fn the_holders_of_a_key_tell_its_first_and_its_last() {
        use crate::declare::liveliness_subscriber::Holding;
        use crate::link_restriction::{FaceLink, RowLinks};
        let mut holders = TokenHolders::new();
        let mut news = |key: &str, holding: Holding| {
            let seen = holders.count(key, FaceLink::UNNAMED, holding);
            holders.tells(key, FaceLink::UNNAMED, holding, seen, RowLinks::ANY)
        };
        assert!(news("t/a", Holding::Gained), "the first holder");
        assert!(!news("t/a", Holding::Gained), "a second holder");
        assert!(
            !news("t/a", Holding::Unheld),
            "an unheld retraction of a key a face holds"
        );
        assert!(!news("t/a", Holding::Lost), "not the last holder");
        assert!(news("t/a", Holding::Lost), "the last holder");
        assert!(
            news("t/a", Holding::Unheld),
            "an unheld retraction of a key no face holds"
        );
        assert!(news("t/b", Holding::Lost), "a holder the count never saw");
        assert!(news("t/a", Holding::Gained), "present again");
    }

    /// Rows restricted to one link each and a row that admits every face, over one key two faces
    /// hold: each row is told the key's `Put` at the first holder among the faces it admits and
    /// its `Delete` at the last of them, and nothing through a face it does not admit. Red on
    /// `TokenHolders::held_through` summing every link's holders (the second face's `Put` and the
    /// first face's `Delete` are not told to the row of that face alone), or on `tells` without
    /// its `links.admits(face)` test (a row is told through a face it does not admit).
    #[cfg(all(feature = "liveliness-subscriber", feature = "shared-application-half"))]
    #[test]
    fn a_row_is_told_a_keys_first_and_last_holder_among_the_faces_it_admits() {
        use crate::declare::liveliness_subscriber::{
            BoxedLivelinessSampleSink, Holding, LivelinessSubscriberTable,
            LocalLivelinessSubscribers, NewsFrom,
        };
        use crate::link_restriction::{FaceLink, LinkRestriction, LinkSlot, RowLinks};
        let only = |n: u8| RowLinks::of(LinkRestriction::only([n]).expect("one slot"));
        let mut table: LivelinessSubscriberTable<BoxedLivelinessSampleSink> =
            LivelinessSubscriberTable::with_sink_backing();
        let sink = || BoxedLivelinessSampleSink::new(|_sample| {});
        for (id, links) in [(1, only(1)), (2, only(2)), (3, RowLinks::ANY)] {
            assert_eq!(
                table.register_unreplayed_linked(id, "t/a", false, links, sink()),
                Ok(true)
            );
        }
        let mut holders = TokenHolders::new();
        let mut news = |holding: Holding, slot: u8| {
            let mut counted = CountedSubscribers {
                subs: &mut table,
                holders: &mut holders,
            };
            let from = NewsFrom {
                historical: false,
                face: FaceLink::of(LinkSlot::new(slot)),
            };
            let mut told = Vec::new();
            let fired = counted.fire_news("t/a", holding, from, |id, _row| told.push(id));
            assert_eq!(fired, told.len());
            told
        };
        assert_eq!(news(Holding::Gained, 1), [1, 3], "the first holder");
        assert_eq!(news(Holding::Gained, 2), [2], "the first through slot 2");
        assert_eq!(news(Holding::Lost, 1), [1], "slot 1's last holder");
        assert_eq!(news(Holding::Lost, 2), [2, 3], "the key's last holder");
        assert_eq!(news(Holding::Unheld, 1), [1, 3], "no face holds it");
    }

    /// A history subscriber restricted to one link is replayed only the keys a face of that link
    /// holds: `t/a`, held through slot 1, and not `t/b`, held through slot 2 alone. Red on
    /// `TokenPresence::replay_to` without its `held_through(key, links) == 0` skip (both keys
    /// replayed).
    #[cfg(all(feature = "liveliness-subscriber", feature = "shared-application-half"))]
    #[test]
    fn a_restricted_history_is_replayed_only_the_keys_its_links_hold() {
        use crate::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
        use crate::declare::liveliness_subscriber::{
            BoxedLivelinessSampleSink, Holding, LivelinessSubscriberTable,
        };
        use crate::link_restriction::{FaceLink, LinkRestriction, LinkSlot, RowLinks};
        let told: Arc<Mutex<Vec<(LivelinessSampleKind, String)>>> =
            Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let told = told.clone();
            BoxedLivelinessSampleSink::new(move |sample: LivelinessSample<'_>| {
                told.lock()
                    .unwrap()
                    .push((sample.kind, sample.keyexpr.to_string()));
            })
        };
        let mut table: LivelinessSubscriberTable<BoxedLivelinessSampleSink> =
            LivelinessSubscriberTable::with_sink_backing();
        let links = RowLinks::of(LinkRestriction::only([1]).expect("one slot"));
        assert_eq!(
            table.register_unreplayed_linked(4, "t/*", true, links, sink),
            Ok(true)
        );
        let mut holders = TokenHolders::new();
        holders.count("t/a", FaceLink::of(LinkSlot::new(1)), Holding::Gained);
        holders.count("t/b", FaceLink::of(LinkSlot::new(2)), Holding::Gained);
        let presence = TokenPresence::of(&holders);
        assert_eq!(presence.keys().collect::<Vec<_>>(), vec!["t/a", "t/b"]);
        assert_eq!(presence.replay_to(&mut table, &mut (), 4), 1);
        assert_eq!(
            *told.lock().unwrap(),
            vec![(LivelinessSampleKind::Put, "t/a".to_string())]
        );
    }

    /// A history subscriber registered in a half two faces share is replayed each key some face's
    /// peer holds, once per key whatever the faces holding it, and no key its pattern misses. Red
    /// on a `TokenPresence::replay_to` that skips its `keyexpr_intersects` test (`u/c` told), or
    /// on a presence that keeps each face's token (`t/a` told twice).
    #[cfg(all(
        feature = "liveliness-subscriber",
        feature = "alloc",
        feature = "shared-application-half"
    ))]
    #[test]
    fn a_history_is_replayed_each_key_some_face_holds_once() {
        use crate::declare::liveliness_sample::LivelinessSampleKind;
        use crate::session_tables::KeyForm;
        let mut observer = SlotObserverOf::<TokenSinks>::new();
        let mut faces = [PeerTables::new(), PeerTables::new()];
        let mut requesters = Req::new();
        let token = |id: u64, key: &str| {
            frame(vec![NetworkMessage::Declare(Box::new(
                fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some(key))),
            ))])
        };
        let mut log = TokenLog::default();
        for (face, id, key) in [(0, 5, "t/a"), (1, 9, "t/a"), (0, 6, "t/b"), (1, 7, "u/c")] {
            let peers = &mut faces[face];
            crate::driver_loop::deliver_frame(&token(id, key), |event| {
                observer.dispatch_event(&mut log, &mut *peers, &mut requesters, event);
            });
        }
        assert!(
            log.0.is_empty(),
            "no subscriber stood while the tokens came"
        );
        let asked = observer
            .tables
            .declare_liveliness_subscriber("t/*", true, KeyForm::default(), AskedRow)
            .expect("a table of the build's bound has room");
        let presence = TokenPresence::of(&observer.token_holders);
        assert_eq!(
            presence.keys().collect::<Vec<_>>(),
            vec!["t/a", "t/b", "u/c"]
        );
        // The trait's lend, not the tables' own: it is the one every storage of the table shares.
        let (_, subscribers) = LivelinessTables::liveliness_mut(&mut observer.tables);
        let subscribers = subscribers.expect("the session tables keep liveliness subscribers");
        assert_eq!(
            presence.replay_to(subscribers, &mut log, u64::from(asked.id)),
            2
        );
        assert_eq!(
            log.0,
            vec![
                (asked.handle, LivelinessSampleKind::Put),
                (asked.handle, LivelinessSampleKind::Put)
            ]
        );
    }

    /// A caller that took each peer token itself (`TakenAhead::tokens`) leaves the tokens' plane
    /// only the mark a responder's `DeclFinal` sets: the token is neither told to a row nor bound
    /// in the peer's table, and the history subscriber's replay is marked ended all the same. The
    /// CONTROL is the same frame with nothing taken, which tells the token and binds it. Turned
    /// red by a plane that takes a token its caller took, or one that drops the history's mark
    /// with it.
    #[cfg(all(feature = "liveliness-subscriber", feature = "alloc"))]
    #[test]
    fn a_caller_that_took_the_tokens_leaves_the_plane_the_history_mark_alone() {
        use crate::declare::liveliness_sample::LivelinessSampleKind;
        use crate::session_tables::KeyForm;
        for taken in [false, true] {
            let mut observer = SlotObserverOf::<TokenSinks>::new();
            let mut peers = PeerTables::new();
            let mut requesters = Req::new();
            let asked = observer
                .tables
                .declare_liveliness_subscriber("t/a", true, KeyForm::default(), AskedRow)
                .expect("a table of the build's bound has room");
            let outcome =
                frame(vec![
                    NetworkMessage::Declare(Box::new(fx::declare_envelope_decl_token(
                        fx::decl_token(5, 0, Some("t/a")),
                    ))),
                    NetworkMessage::Declare(Box::new(
                        fx::declare_envelope_decl_final_with_interest(u64::from(asked.id)),
                    )),
                ]);
            let mut log = TokenLog::default();
            crate::driver_loop::deliver_frame(&outcome, |event| {
                observer.dispatch_event_among(
                    &mut log,
                    &mut peers,
                    &mut requesters,
                    event,
                    &NoOtherPeers,
                    TakenAhead {
                        queries: false,
                        tokens: taken,
                        declares: false,
                    },
                );
            });
            let ended = observer
                .tables
                .liveliness_subscribers()
                .get(asked.handle)
                .expect("the subscriber stands")
                .history_complete();
            assert!(ended, "the history's end is marked either way");
            if taken {
                assert!(
                    log.0.is_empty(),
                    "a token the caller took is told to no row"
                );
                assert_eq!(peers.tokens.count(), 0, "nor bound by the plane");
            } else {
                assert_eq!(
                    log.0,
                    vec![(asked.handle, LivelinessSampleKind::Put)],
                    "CONTROL: the token is told"
                );
                assert_eq!(peers.tokens.count(), 1, "CONTROL: and bound");
            }
        }
    }

    /// The same two messages in both tests: a Push and a `DeclareSubscriber`, each
    /// naming id 7 with `M=0`.
    fn own_alias_frame() -> DriverLoopOutcome {
        frame(vec![
            NetworkMessage::Push(Box::new(push_own_alias(7))),
            NetworkMessage::Declare(Box::new(fx::declare_envelope_decl_subscriber(
                fx::decl_subscriber_nonlocal(1, 7, None),
            ))),
        ])
    }

    #[test]
    fn an_own_space_alias_resolves_through_the_slot_fan_on_both_planes() {
        let mut f = fixture(true);
        let outcome = own_alias_frame();
        crate::driver_loop::deliver_frame(&outcome, |event| {
            f.observer
                .dispatch_event(&mut (), &mut f.peers, &mut f.requesters, event);
        });
        assert_eq!(
            *f.ours.lock().unwrap(),
            vec!["ours/x".to_string()],
            "the Push plane resolved id 7 in OUR space"
        );
        assert!(
            f.theirs.lock().unwrap().is_empty(),
            "a fan handing over the peer table alone would have fired this one"
        );
        assert_eq!(
            *f.declared.lock().unwrap(),
            vec!["ours/x".to_string()],
            "the declare-subscriber plane resolved id 7 in OUR space"
        );
    }

    /// A dispatch whose caller takes the frame's Declares one message at a time
    /// (`TakenAhead::declares`) tells the declaration planes none of them, and the caller's
    /// dispatch of the one `Declare` tells it as the frame's would have. The CONTROL is the same
    /// frame with nothing taken, which tells it in the frame's pass. Turned red by a frame pass that
    /// tells a Declare its caller took, which a watch would be told twice, or a message dispatch
    /// that tells nothing. A build that lends every record (`OWNED_RECORDS` false) delivers the
    /// frame as records lent one at a time, each one message already, which the planes tell
    /// whatever the caller says it took: there the frame's pass tells it in both rounds.
    #[cfg(feature = "declare-subscriber")]
    #[test]
    fn a_caller_that_takes_the_declares_tells_each_once_by_its_message() {
        let owned = crate::driver_loop::OWNED_RECORDS;
        for taken in [false, true] {
            let mut f = fixture(true);
            let outcome = own_alias_frame();
            crate::driver_loop::deliver_frame(&outcome, |event| {
                f.observer.dispatch_event_beside_subscribers(
                    &mut (),
                    &mut f.peers,
                    &mut f.requesters,
                    event,
                    &NoOtherPeers,
                    TakenAhead {
                        declares: taken,
                        ..TakenAhead::default()
                    },
                )
            });
            let told: Vec<String> = if taken && owned {
                Vec::new()
            } else {
                vec!["ours/x".to_string()]
            };
            assert_eq!(*f.declared.lock().unwrap(), told, "the frame's pass");
            if taken && owned {
                let declare = NetworkMessage::Declare(Box::new(
                    fx::declare_envelope_decl_subscriber(fx::decl_subscriber_nonlocal(1, 7, None)),
                ));
                f.observer.dispatch_declare_message(
                    &mut f.peers,
                    &f.requesters,
                    &declare,
                    &NoOtherPeers,
                );
                assert_eq!(
                    *f.declared.lock().unwrap(),
                    vec!["ours/x".to_string()],
                    "the message's dispatch tells it once"
                );
            }
        }
    }

    /// The session's own half of a matching verdict answers each kind from its own side: a
    /// publisher from the session's own subscribers where its locality admits them, else from what
    /// the other faces' peers declare, and a querier from neither of those.
    ///
    /// # Control
    ///
    /// A half that dropped the locality test reds `remote only`; one that read a publisher off
    /// the other faces alone reds `own subscriber`; one that asked a querier the subscribers
    /// reds `no queryable answers`.
    #[cfg(feature = "session-matching")]
    #[test]
    fn the_own_half_answers_each_kind_from_its_own_side() {
        use crate::declare::remote::Criterion;
        use crate::declare::subscriber::PublisherCriterion;
        struct EverySubscriber;
        impl OtherPeers for EverySubscriber {
            fn subscribes(&self, _criterion: &PublisherCriterion) -> bool {
                true
            }
        }
        let f = fixture(false);
        let tables = &f.observer.tables;
        let publisher = |locality| {
            Criterion::Publisher(PublisherCriterion::new("ours/x", locality).expect("a short key"))
        };
        assert!(
            SlotObserver::own_half(tables, &NoOtherPeers, &publisher(Locality::Any)),
            "own subscriber"
        );
        assert!(
            !SlotObserver::own_half(tables, &NoOtherPeers, &publisher(Locality::Remote)),
            "remote only"
        );
        assert!(
            SlotObserver::own_half(tables, &EverySubscriber, &publisher(Locality::Remote)),
            "another face's"
        );
        let querier = Criterion::Querier(
            crate::declare::queryable::QuerierCriterion::new("ours/x", Locality::Any, false)
                .expect("a short key"),
        );
        assert!(
            !SlotObserver::own_half(tables, &EverySubscriber, &querier),
            "no queryable answers"
        );
    }

    /// The anti-vacuity twin: the same frame against a session with no own space
    /// installed resolves nothing on either plane, so the witness above would not
    /// pass on a peer table that merely happened to be empty.
    #[test]
    fn without_an_own_space_the_slot_fan_refuses_the_same_frame_on_both_planes() {
        let mut f = fixture(false);
        let outcome = own_alias_frame();
        crate::driver_loop::deliver_frame(&outcome, |event| {
            f.observer
                .dispatch_event(&mut (), &mut f.peers, &mut f.requesters, event);
        });
        assert!(
            f.ours.lock().unwrap().is_empty() && f.theirs.lock().unwrap().is_empty(),
            "an M=0 alias must refuse with no own space, never fall back to the peer's table"
        );
        assert!(f.declared.lock().unwrap().is_empty());
    }

    /// A sink that counts the bursts a drain opens and sends nothing.
    #[cfg(feature = "interest-answer")]
    #[derive(Default)]
    struct Bursts(core::cell::Cell<usize>);

    #[cfg(feature = "interest-answer")]
    impl ResponseSink for Bursts {
        #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
        fn send_reply_parts(&self, _parts: crate::reply_stage::ReplyParts<'_>) {}

        #[cfg(feature = "codec-response-final")]
        fn send_response_final(
            &self,
            _request_id: crate::wire_id::RequestId,
            _qos: crate::sample::QosLevel,
        ) {
        }

        fn begin_burst(&self) -> bool {
            self.0.set(self.0.get() + 1);
            true
        }
    }

    #[cfg(feature = "interest-answer")]
    impl DeclareReplySink for Bursts {
        #[cfg(feature = "liveliness-token")]
        fn send_declare_token_reply(&self, _token_id: u64, _keyexpr: &str, _interest_id: u64) {}

        fn send_declare_final_reply(&self, _interest_id: u64) {}

        fn send_declare_subscriber_reply(
            &self,
            _subscriber_id: u64,
            _keyexpr: &str,
            _interest_id: u64,
        ) {
        }

        #[cfg(feature = "declare-undeclare")]
        fn send_undeclare_subscriber_reply(&self, _subscriber_id: u64) {}
    }

    #[cfg(feature = "interest-answer")]
    impl LivelinessGetPrune for Bursts {
        #[cfg(feature = "liveliness-get")]
        fn prune_liveliness_get_interest(&self, _interest_id: u64) {}
    }

    /// A drain with nothing staged opens no burst, whose close takes the lock of every conduit to
    /// send what it gathered: what follows every received Push, eight here, each burst-free. The
    /// CONTROL is a drain with an answer to the peer's interest staged, which opens one.
    #[cfg(feature = "interest-answer")]
    #[test]
    fn a_drain_with_nothing_staged_opens_no_burst() {
        let mut f = fixture(false);
        let bursts = Bursts::default();
        for _ in 0..8 {
            f.observer
                .flush_pending_replies(&mut f.peers, &mut f.requesters, &bursts);
            f.observer
                .flush_pending(&mut f.peers, &mut f.requesters, &bursts);
        }
        assert_eq!(bursts.0.get(), 0, "sixteen drains of nothing, no burst");
        let staged = f
            .observer
            .tables
            .subscribers
            .respond_to_subscriber_interest_borrowed(
                &mut f.peers.subscribers,
                9,
                Some("ours/x"),
                false,
                true,
                false,
            );
        assert!(staged > 0, "a subscription answers the interest");
        f.observer
            .flush_pending_replies(&mut f.peers, &mut f.requesters, &bursts);
        assert_eq!(
            bursts.0.get(),
            1,
            "CONTROL: a staged answer opens one burst"
        );
        f.observer
            .flush_pending_replies(&mut f.peers, &mut f.requesters, &bursts);
        assert_eq!(bursts.0.get(), 1, "and the drain took it");
    }
}

#[cfg(all(test, feature = "alloc"))]
mod lent_tests {
    //! An observer whose application tables a session's arena lent: the rows lent are what bound
    //! them, and the tables answer a peer side of another policy.
    use super::*;
    use crate::bounded::ARENA_ALIGN;
    use crate::limits::SessionLimits;
    use crate::locality::Locality;
    use crate::registry_error::RegisterError;
    use crate::reply::ReplyHandle;
    use crate::reply_acceptance::ReplyAcceptance;
    use crate::reply_sink::{BoxedReplySink, ReplyView};
    use crate::sink::{BoxedSink, SampleView};
    use crate::wire_id::RequestId;
    use core::ptr::NonNull;

    /// One block of an arena's memory, aligned as an arena's spans start.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block([u8; ARENA_ALIGN]);

    /// An arena over `bytes` bytes the test process leaks, so it outlives every table lent from it.
    pub(super) fn arena(bytes: usize) -> Arena {
        let blocks = bytes.div_ceil(ARENA_ALIGN);
        let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least
        // `bytes` bytes, and is leaked, so nothing else uses it and it outlives every lent table.
        unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) }
    }

    /// A key arena of `bytes` bytes of blocks, lent from an arena of its own, so an arena tables
    /// are lent from is laid out by their plan alone.
    pub(super) fn keys(bytes: usize) -> KeySpace {
        arena(KeySpace::span_bytes(bytes).expect("a small key arena"))
            .lend_keys(bytes, SessionLimits::defaults().max_keyexpr_bytes_held())
            .expect("the arena is the key arena's span")
    }

    fn sink() -> BoxedSink {
        BoxedSink::new(|_sample: &dyn SampleView| {})
    }

    /// An observer of `subscribers` lent rows whose patterns are kept in `keys`.
    fn lent_in(subscribers: usize, keys: KeySpace) -> SlotObserverOf<HeapSinks, Lent> {
        let rows = RegistryRows {
            subscribers,
            ..RegistryRows::default()
        };
        SlotObserverOf::<HeapSinks, Lent>::lent(
            &mut arena(1 << 16),
            keys,
            rows,
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows")
    }

    fn lent_with(subscribers: usize) -> SlotObserverOf<HeapSinks, Lent> {
        lent_in(subscribers, keys(4096))
    }

    /// The callbacks of the table set an observer keeps its subscriptions in: boxed closures for
    /// the subscribers, none for the kinds these tests declare none of.
    pub(super) enum BoxedRows {}

    impl RowCallbacks for BoxedRows {
        type Subscriber = BoxedSink;
        type Queryable = NoSink;
        type LivelinessSubscriber = NoSink;
        type Matching = NoSink;
        type Reply = NoSink;
        type QueryablePresence = crate::session_tables::Present;
        type LivelinessPresence = crate::session_tables::Present;
        type FilterPresence = crate::session_tables::Present;
        type GetPresence = crate::session_tables::Present;
    }

    /// An observer whose subscriptions are kept in the session's one table set.
    pub(super) struct TableSinks;

    impl ObserverSinks for TableSinks {
        type Subscriber = BoxedSink;
        type SubscriberId = crate::session_tables::SubscriberHandle;
        type QueryableId = crate::session_tables::QueryableHandle;
        type LivelinessSubscriberId = crate::session_tables::LivelinessSubscriberHandle;
        type Delivery = ();
        type Tables<P: Storage> = SessionTables<BoxedRows, P>;
        type Queryable = NoSink;
        type LivelinessSubscriber = NoSink;
        type Declared = NoSink;
        type Undeclared = NoSink;
    }

    /// An observer of table-set subscriptions lent `subscribers` rows of that set.
    fn table_set_lent(subscribers: usize) -> SlotObserverOf<TableSinks, Lent> {
        let rows = TableRows {
            subscribers,
            ..TableRows::default()
        };
        SlotObserverOf::<TableSinks, Lent>::lent(
            &mut arena(1 << 16),
            keys(4096),
            rows,
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows")
    }

    /// A table set holding the observer's subscriptions is lent the rows its `TableRows` state:
    /// one row lent, the second subscription is refused as a full table, and a set lent none
    /// refuses the first.
    #[test]
    fn a_lent_table_set_keeps_the_subscriptions_its_rows_hold() {
        use crate::session_tables::KeyForm;
        let mut observer = table_set_lent(1);
        observer
            .tables
            .declare_subscriber("demo/a", Locality::Any, KeyForm::default(), sink())
            .expect("the one row is free");
        let refused = observer
            .tables
            .declare_subscriber("demo/b", Locality::Any, KeyForm::default(), sink())
            .expect_err("one row was lent");
        assert!(matches!(refused.why, RegisterError::TableFull));
        assert!(observer.tables.has_local_matching("demo/a"));
        assert!(!observer.tables.has_local_matching("demo/b"));

        let mut none = table_set_lent(0);
        let refused = none
            .tables
            .declare_subscriber("demo/a", Locality::Any, KeyForm::default(), sink())
            .expect_err("no row was lent");
        assert!(matches!(refused.why, RegisterError::TableFull));
    }

    /// The own zid a peer's tables hold is inline whatever their policy: a side of the lent policy,
    /// lent no rows at all, keeps it.
    #[test]
    fn a_lent_peer_side_keeps_its_own_zid() {
        let mut side = crate::pubsub::SubscriberPeer::<Lent>::default();
        assert!(side.set_own_zid_bytes(&[1, 2, 3]));
        assert_eq!(side.own_zid(), Some(&[1u8, 2, 3][..]));
    }

    /// The application's tables answer the tables of a peer of any storage policy: a lent observer
    /// dispatches against a peer of the static policy, and a lost link drops what that peer
    /// declared, which is nothing here.
    #[test]
    fn a_lent_observer_dispatches_against_a_peer_of_the_static_policy() {
        let mut observer = lent_with(2);
        let mut peers = PeerTables::<crate::bounded::Static>::new_static();
        let mut requesters = Requesters::<BoxedReplySink, BoxedReplySink>::new();
        observer.dispatch_event(
            &mut (),
            &mut peers,
            &mut requesters,
            IterationEvent::AppWake,
        );
        assert_eq!(observer.flush_declarations_on_link_loss(&mut peers), 0);
    }

    /// Two subscriptions lent, under a quota that admits more: the third is refused as a full
    /// table, and the row an unregistration gives back takes the next.
    #[test]
    fn a_lent_observer_refuses_past_the_rows_it_was_lent() {
        let mut observer = lent_with(2);
        let first = observer
            .tables
            .subscribers
            .register_sink("demo/a", Locality::Any, sink())
            .expect("a row is free");
        observer
            .tables
            .subscribers
            .register_sink("demo/b", Locality::Any, sink())
            .expect("the last row is free");
        assert!(matches!(
            observer
                .tables
                .subscribers
                .register_sink("demo/c", Locality::Any, sink()),
            Err(RegisterError::TableFull)
        ));
        assert!(observer.tables.subscribers.unregister(first));
        assert!(observer
            .tables
            .subscribers
            .register_sink("demo/c", Locality::Any, sink())
            .is_ok());
    }

    /// A wild key is canonized in a working buffer of its own, not one of the table's lent
    /// policy, so the lent tables take it as any other key.
    #[test]
    fn a_lent_observer_takes_a_wild_key() {
        let mut observer = lent_with(1);
        assert!(observer
            .tables
            .subscribers
            .register_sink("demo/**", Locality::Any, sink())
            .is_ok());
    }

    /// The registries of a lent observer are each lent their own rows: one queryable row lent,
    /// the second queryable is refused as a full table, and the subscriber table's row is its own.
    #[cfg(feature = "query-queryable")]
    #[test]
    fn a_lent_observers_registries_are_each_lent_their_own_rows() {
        use crate::query_sink::{BoxedQuerySink, QueryView, ReplyOut};
        let answer = || BoxedQuerySink::new(|_q: &dyn QueryView, _r: &mut dyn ReplyOut| {});
        let rows = RegistryRows {
            subscribers: 1,
            queryables: 1,
            ..RegistryRows::default()
        };
        let mut observer = SlotObserverOf::<HeapSinks, Lent>::lent(
            &mut arena(1 << 16),
            keys(4096),
            rows,
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows");
        observer
            .tables
            .queryables
            .register_sink("q/a", Locality::Any, false, answer())
            .expect("the one queryable row is free");
        assert!(matches!(
            observer
                .tables
                .queryables
                .register_sink("q/b", Locality::Any, false, answer()),
            Err(RegisterError::TableFull)
        ));
        observer
            .tables
            .subscribers
            .register_sink("demo/a", Locality::Any, sink())
            .expect("the subscriber table's row is its own");
    }

    /// An arena without the room refuses the observer: nothing past what it has is lent. (A build
    /// whose ceiling is under one row refuses it past the ceiling instead; either is a refusal.)
    #[test]
    fn a_lent_observer_the_arena_cannot_hold_is_refused() {
        let rows = RegistryRows {
            subscribers: 1,
            ..RegistryRows::default()
        };
        let refused = SlotObserverOf::<HeapSinks, Lent>::lent(
            &mut arena(0),
            keys(64),
            rows,
            &SessionLimits::defaults(),
        );
        assert!(refused.is_err());
    }

    /// The session's own tokens are a registry of the application's tables, lent its own rows with
    /// them: one row takes one token, the second is refused as a full table, and the tables answer
    /// a peer's Interest from that registry. Turned red by tables that keep no registry of the
    /// tokens, by one lent no rows of its own, or by tables that answer from another holder.
    #[cfg(feature = "liveliness-token")]
    #[test]
    fn a_lent_observers_tokens_are_a_registry_of_its_tables_lent_their_own_rows() {
        let rows = RegistryRows {
            local_tokens: 1,
            ..RegistryRows::default()
        };
        let mut observer = SlotObserverOf::<HeapSinks, Lent>::lent(
            &mut arena(1 << 16),
            keys(4096),
            rows,
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows");
        assert_eq!(observer.tables.local_tokens.register(7, "live/a"), Ok(true));
        assert_eq!(
            observer.tables.local_tokens.register(8, "live/b"),
            Err(RegisterError::TableFull)
        );
        let mut held = std::vec::Vec::new();
        crate::declare::local_token::HeldTokens::each_token(
            ObserverTables::held_tokens(&observer.tables),
            crate::link_restriction::FaceLink::UNNAMED,
            &mut |id, key| held.push((id, std::string::String::from(key))),
        );
        assert_eq!(held, [(7, std::string::String::from("live/a"))]);
    }

    /// The requesters of one face, with the heap profile's reply sinks.
    type Lending = Requesters<BoxedReplySink, BoxedReplySink, Lent>;

    /// The requesters of one face, `queries` rows of pending queries and `gets` of liveliness
    /// snapshots lent from an arena of their own.
    fn requesters(queries: usize, gets: usize) -> Lending {
        requesters_in(queries, gets, keys(4096))
    }

    /// [`requesters`] whose pending queries keep their keys in `keys`.
    fn requesters_in(queries: usize, gets: usize, keys: KeySpace) -> Lending {
        Lending::lent(
            &mut arena(1 << 16),
            keys,
            RequesterRows {
                queries,
                liveliness_gets: gets,
            },
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows")
    }

    fn reply_sink() -> BoxedReplySink {
        BoxedReplySink::new(|_reply: &dyn ReplyView| {}, |_rid: RequestId| {})
    }

    /// A session that asks nothing lends its requester side no byte of its arena, whatever rows
    /// its plan states. The CONTROL is the requesters of a session that asks, lent the same rows,
    /// which take bytes for them.
    #[test]
    fn no_requesters_take_no_byte_of_the_arena() {
        let rows = RequesterRows {
            queries: 2,
            liveliness_gets: 0,
        };
        assert_eq!(NoRequesters::arena_bytes(rows), Some(0));
        let mut none = arena(1 << 12);
        let mut held = NoRequesters::lent(&mut none, keys(256), rows, &SessionLimits::defaults())
            .expect("nothing to refuse");
        held.clear();
        assert_eq!(none.high_water(), 0);
        assert!(
            Lending::arena_bytes(rows).expect("small") > 0,
            "CONTROL: the requesters of a session that asks take bytes for the rows"
        );
    }

    /// Hold query `rid` pending in `requesters`, accepting a reply on any key.
    fn hold(requesters: &mut Lending, rid: RequestId) -> Result<ReplyHandle, RegisterError> {
        requesters
            .replies
            .register_sink(rid, 1, None, ReplyAcceptance::Any, reply_sink())
    }

    /// Two pending queries lent: the third get finds no room and is refused as a full table, and
    /// the row its end gives back holds the next.
    #[test]
    fn lent_requesters_refuse_a_get_past_their_rows() {
        let mut requesters = requesters(2, 1);
        assert!(requesters.replies.has_room());
        hold(&mut requesters, 1).expect("a row is free");
        hold(&mut requesters, 2).expect("the last row is free");
        assert!(!requesters.replies.has_room(), "both rows hold a query");
        assert!(matches!(
            hold(&mut requesters, 3),
            Err(RegisterError::TableFull)
        ));
        assert_eq!(requesters.replies.len(), 2, "the refusal held nothing");
        assert!(requesters.replies.unregister(1));
        assert!(requesters.replies.has_room());
        hold(&mut requesters, 3).expect("the row given back holds the next");
    }

    /// A requester of the lent policy that no arena lent rows to has no room, and refuses a get
    /// before anything is put in it: the fallback of a face no table was planned for.
    #[test]
    fn an_unlent_requester_refuses_every_get_before_holding_it() {
        let mut requesters = Lending::default();
        assert!(!requesters.replies.has_room());
        assert!(matches!(
            hold(&mut requesters, 1),
            Err(RegisterError::TableFull)
        ));
        assert!(requesters.replies.is_empty());
    }

    /// The patterns of a lent observer's subscriptions lie in the key arena it was handed, a block
    /// each as long as the pattern, and match as they did inline: a subscription on `demo/a/x`
    /// matches `demo/a/x` and not `demo/b`. Its unregistration gives the block back, and the next
    /// pattern of that length takes the same bytes.
    #[test]
    fn a_lent_observers_patterns_lie_in_the_key_arena_and_match_as_before() {
        use crate::key_arena::block_bytes;

        let keys = keys(256);
        let mut observer = lent_in(2, keys);
        let id = observer
            .tables
            .subscribers
            .register_sink("demo/a/x", Locality::Any, sink())
            .expect("a row and a block are free");
        assert!(observer.tables.subscribers.has_local_matching("demo/a/x"));
        assert!(!observer.tables.subscribers.has_local_matching("demo/b"));
        assert_eq!(
            keys.counts().used,
            block_bytes("demo/a/x".len()).expect("short"),
            "one block of the pattern's length"
        );
        let peak = keys.counts().peak;
        assert!(observer.tables.subscribers.unregister(id));
        assert_eq!(keys.counts().used, 0, "the block went back");
        observer
            .tables
            .subscribers
            .register_sink("demo/c/y", Locality::Any, sink())
            .expect("the block given back holds the next");
        assert!(observer.tables.subscribers.has_local_matching("demo/c/y"));
        assert_eq!(keys.counts().peak, peak, "the same bytes, taken again");
    }

    /// A subscription whose pattern finds no room in the observer's key arena is refused as a
    /// full table refuses it, with a row still free, and counted by the arena; the block an
    /// unregistration gives back takes it.
    #[test]
    fn a_lent_observer_refuses_a_pattern_its_key_arena_cannot_hold() {
        use crate::key_arena::block_bytes;

        let keys = keys(block_bytes("demo/k/1".len()).expect("short"));
        let mut observer = lent_in(2, keys);
        let first = observer
            .tables
            .subscribers
            .register_sink("demo/k/1", Locality::Any, sink())
            .expect("room for one pattern");
        assert!(matches!(
            observer
                .tables
                .subscribers
                .register_sink("demo/k/2", Locality::Any, sink()),
            Err(RegisterError::TableFull)
        ));
        assert_eq!(
            (observer.tables.subscribers.len(), keys.counts().refused),
            (1, 1),
            "(subscriptions held, keys the arena refused)"
        );
        assert!(observer.tables.subscribers.unregister(first));
        assert!(observer
            .tables
            .subscribers
            .register_sink("demo/k/2", Locality::Any, sink())
            .is_ok());
    }

    /// A pending get gated on its keyexpr keeps that keyexpr in the key arena; one the arena has no
    /// room for is refused as a full table refuses it, while a get that accepts any key takes no
    /// key and is held. Its end gives the block back.
    #[test]
    fn a_lent_get_whose_key_finds_no_room_is_refused_as_a_full_table() {
        use crate::key_arena::block_bytes;

        let keys = keys(block_bytes("demo/q/1".len()).expect("short"));
        let mut requesters = requesters_in(3, 0, keys);
        requesters
            .replies
            .register_sink(
                1,
                1,
                None,
                ReplyAcceptance::Matching("demo/q/1"),
                reply_sink(),
            )
            .expect("room for one key");
        assert!(matches!(
            requesters.replies.register_sink(
                2,
                1,
                None,
                ReplyAcceptance::Matching("demo/q/2"),
                reply_sink()
            ),
            Err(RegisterError::TableFull)
        ));
        hold(&mut requesters, 3).expect("a get on any key takes no key");
        assert_eq!(requesters.replies.len(), 2);
        assert!(requesters.replies.unregister(1));
        assert_eq!(keys.counts().used, 0, "the get's end gave its key back");
        requesters
            .replies
            .register_sink(
                2,
                1,
                None,
                ReplyAcceptance::Matching("demo/q/2"),
                reply_sink(),
            )
            .expect("the block given back holds the next key");
    }

    /// What lending a face's requesters takes from an arena is what their plan states, to the byte.
    #[test]
    fn lent_requesters_take_the_bytes_their_plan_states() {
        let rows = RequesterRows {
            queries: 3,
            liveliness_gets: 2,
        };
        let mut memory = arena(1 << 16);
        let lent = Lending::lent(&mut memory, keys(64), rows, &SessionLimits::defaults())
            .expect("the arena has the rows");
        let planned = Lending::arena_bytes(rows).expect("within the address space");
        assert_eq!(memory.high_water(), planned);
        drop(lent);
    }

    /// An arena short of one face's requesters refuses them.
    #[test]
    fn lent_requesters_the_arena_cannot_hold_are_refused() {
        let rows = RequesterRows {
            queries: 1,
            liveliness_gets: 0,
        };
        let refused = Lending::lent(&mut arena(0), keys(64), rows, &SessionLimits::defaults());
        assert!(refused.is_err());
    }

    /// A liveliness snapshot that ends leaves its marker, and draining the markers keeps the rows
    /// the arena lent: the next snapshot is held in them.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn lent_liveliness_gets_keep_their_rows_across_a_drain() {
        let mut requesters = requesters(1, 1);
        let gets = &mut requesters.liveliness_gets;
        assert_eq!(gets.register(7, Some(10), reply_sink()), Ok(true));
        assert_eq!(gets.sweep_timed_out(11), 1);
        let drained: std::vec::Vec<u64> = gets.take_finalized().into_iter().collect();
        assert_eq!(drained, std::vec![7]);
        assert!(gets.take_finalized().is_empty());
        assert_eq!(
            gets.register(8, None, reply_sink()),
            Ok(true),
            "the drain kept the rows the arena lent"
        );
    }

    /// A lent table answers a peer side of the build's profile: a subscription registered after
    /// the peer's FUTURE interest is staged for that peer when it reconciles.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    #[test]
    fn a_lent_table_stages_a_future_push_for_a_peer_of_another_policy() {
        let mut observer = lent_with(2);
        let mut peer: crate::pubsub::SubscriberPeer = crate::pubsub::SubscriberPeer::default();
        let now = observer
            .tables
            .subscribers
            .respond_to_subscriber_interest_borrowed(
                &mut peer,
                7,
                Some("demo/a"),
                false,
                true,
                true,
            );
        assert_eq!(now, 0, "nothing subscribes yet");
        let _ = peer.take_staged_sub_interest_replies();
        let id = observer
            .tables
            .subscribers
            .register_sink("demo/a", Locality::Any, sink())
            .expect("a row is free");
        peer.reconcile(&observer.tables.subscribers);
        let staged = peer.take_staged_sub_interest_replies();
        assert!(staged.iter().any(|item| matches!(
            item,
            crate::pubsub::SubInterestReply::Concrete {
                interest_id: 7,
                subscription_id,
            } if *subscription_id == id.as_u64()
        )));
    }

    /// Faces that say nothing of queryables answer no querier: what an engine that reads no
    /// queryable a peer declares relies on, in a build that has the plane for another crate.
    #[cfg(all(feature = "declare-queryable", feature = "declare-subscriber"))]
    #[test]
    fn faces_that_say_nothing_of_queryables_answer_no_querier() {
        struct SubscribersOnly;
        impl OtherPeers for SubscribersOnly {
            fn subscribes(
                &self,
                _criterion: &crate::declare::subscriber::PublisherCriterion,
            ) -> bool {
                true
            }
        }
        let querier =
            crate::declare::queryable::QuerierCriterion::new("demo/q", Locality::Remote, false)
                .expect("a short key");
        assert!(!SubscribersOnly.answers(&querier));
        let publisher =
            crate::declare::subscriber::PublisherCriterion::new("demo/q", Locality::Remote)
                .expect("a short key");
        assert!(
            SubscribersOnly.subscribes(&publisher),
            "CONTROL: the method the faces do say is theirs"
        );
    }

    /// The watchers' lists of the observer are lent from its arena, the session's
    /// `MAX_DECL_OBSERVERS` rows each: a session that admits fewer watchers is lent fewer bytes, by
    /// what `arena_bytes` states for the rows between, and a watcher past the rows is
    /// refused on each plane. Turned red by lists of the build's profile, or lent other rows.
    #[cfg(feature = "declare-subscriber")]
    #[test]
    fn lent_watcher_lists_take_the_sessions_rows_and_refuse_one_more() {
        use crate::decl_sink::BoxedDeclSink;
        type App = SlotObserverOf<HeapSinks, Lent>;
        let mut lowered = SessionLimits::defaults();
        // A build whose value is one, or whose domain holds its value alone, has no lower one.
        if caps::MAX_DECL_OBSERVERS < 2
            || lowered
                .select_max_decl_observers(Quota::at_most(1))
                .is_err()
        {
            return;
        }
        assert_eq!(App::decl_watcher_rows(&lowered), Ok(1));
        assert_eq!(
            App::decl_watcher_rows(&SessionLimits::defaults()),
            Ok(caps::MAX_DECL_OBSERVERS)
        );
        let mut one = arena(1 << 16);
        let mut observer = App::lent(&mut one, keys(64), Default::default(), &lowered)
            .expect("the arena has the rows");
        let mut built = arena(1 << 16);
        let _built = App::lent(
            &mut built,
            keys(64),
            Default::default(),
            &SessionLimits::defaults(),
        )
        .expect("the arena has the rows");
        let between = App::arena_bytes(caps::MAX_DECL_OBSERVERS)
            .zip(App::arena_bytes(1))
            .map(|(all, least)| all - least);
        assert_eq!(
            Some(built.high_water() - one.high_water()),
            between,
            "the lists are lent the session's rows, from the arena"
        );

        observer
            .remote_subscribers
            .on_subscriber_declared_sink(BoxedDeclSink::new(|_| {}))
            .expect("within the row");
        assert_eq!(
            observer
                .remote_subscribers
                .on_subscriber_declared_sink(BoxedDeclSink::new(|_| {})),
            Err(RegisterError::TableFull)
        );
        #[cfg(feature = "declare-queryable")]
        {
            observer
                .remote_queryables
                .on_queryable_declared_sink(BoxedDeclSink::new(|_| {}))
                .expect("within the row");
            assert_eq!(
                observer
                    .remote_queryables
                    .on_queryable_declared_sink(BoxedDeclSink::new(|_| {})),
                Err(RegisterError::TableFull)
            );
        }
        #[cfg(feature = "liveliness-token")]
        {
            observer
                .liveliness
                .on_token_declared_sink(BoxedDeclSink::new(|_| {}))
                .expect("within the row");
            assert_eq!(
                observer
                    .liveliness
                    .on_token_declared_sink(BoxedDeclSink::new(|_| {})),
                Err(RegisterError::TableFull)
            );
        }
    }

    /// The observer's own lists, its watchers', are lent after its application tables through the
    /// description a region places them by: each at the offset the plan's count of the lines before
    /// it says, none meeting, each holding its count, and the lines summed are what `arena_bytes`
    /// counts; the session's own tokens are its tables', so the observer keeps no key line, and a
    /// count of them past the build's bound is refused by the tables. Turned red by a line of
    /// another count (a watcher list lent the build's bound), or by `arena_bytes` counting what
    /// the lend does not take.
    #[test]
    fn lent_observer_lists_lie_where_their_description_counts_them() {
        type App = SlotObserverOf<HeapSinks, Lent>;
        let limits = SessionLimits::defaults();
        let watchers = App::decl_watcher_rows(&limits).expect("the build's value");
        let rows = RegistryRows {
            local_tokens: caps::MAX_LOCAL_TOKENS.min(2),
            ..RegistryRows::default()
        };
        let mut lent_from = arena(1 << 16);
        let observer =
            App::lent(&mut lent_from, keys(256), rows, &limits).expect("the arena has the rows");
        // SAFETY: the lines are the lent observer's own description, read and not written.
        let laid = unsafe {
            crate::bounded::assert_lent_as_described(
                NonNull::from(&observer).cast::<u8>(),
                core::mem::size_of::<App>(),
                App::LINES.seq_lines(),
                &App::counts(watchers),
            )
        };
        assert_eq!(Some(laid), App::arena_bytes(watchers));
        assert_eq!(
            App::LINES.key_lines().len(),
            0,
            "the observer's lists keep no key: the session's own tokens are its tables'"
        );
        #[cfg(feature = "liveliness-token")]
        {
            let past = RegistryRows {
                local_tokens: caps::MAX_LOCAL_TOKENS + 1,
                ..RegistryRows::default()
            };
            assert!(
                App::lent(&mut arena(1 << 16), keys(64), past, &limits).is_err(),
                "a count of tokens past the build's bound"
            );
        }
    }
}

#[cfg(all(test, feature = "liveliness-token"))]
mod token_listener_tests {
    use super::*;
    use crate::declare::liveliness::LivelinessRegistry;

    /// The listeners on the tokens a peer declares are held as the types the observer's sinks
    /// name, as the listeners on its subscribers and queryables are: an observer of closed sinks
    /// holds no boxed closure for them.
    ///
    /// # Control
    ///
    /// Typing the token listeners as boxed closures whatever the sinks fails to compile the
    /// borrow below.
    #[test]
    fn the_token_listeners_are_the_types_the_sinks_name() {
        fn listeners<K: ObserverSinks>(
            observer: &SlotObserverOf<K>,
        ) -> &LivelinessRegistry<K::Declared, K::Undeclared> {
            &observer.liveliness
        }
        let observer = SlotObserverOf::<NoSinks>::default();
        assert_eq!(listeners(&observer).on_decl_len(), 0);
        assert_eq!(listeners(&observer).on_undecl_len(), 0);
    }
}

#[cfg(all(test, feature = "alloc"))]
mod on_use_tests {
    //! An observer and a face's requesters of the on-use policy: each table made with its count and
    //! no memory, taking its rows at its first entry and refusing past its count, its keys counted
    //! against the session's key budget.
    use super::lent_tests::TableSinks;
    use super::*;
    use crate::bounded::OnUse;
    use crate::limits::SessionLimits;
    use crate::locality::Locality;
    use crate::on_use::KeyBudget;
    use crate::registry_error::RegisterError;
    use crate::reply::ReplyHandle;
    use crate::reply_acceptance::ReplyAcceptance;
    use crate::reply_sink::{BoxedReplySink, ReplyView};
    use crate::session_tables::{KeyForm, TableRows};
    use crate::sink::{BoxedSink, SampleView};
    use crate::wire_id::RequestId;

    /// A key budget of `bytes` the test leaks, so it outlives every table and key counted against
    /// it.
    fn budget(bytes: usize) -> &'static KeyBudget {
        std::boxed::Box::leak(std::boxed::Box::new(KeyBudget::new(
            bytes,
            SessionLimits::defaults().max_keyexpr_bytes_held(),
        )))
    }

    /// The handle the tables of a test make their keys through, counted against `budget`.
    fn keys_of(budget: &'static KeyBudget) -> crate::on_use::BudgetKeys {
        // SAFETY: the budget is leaked, so it neither moves nor goes while the tables and their keys
        // live.
        unsafe { budget.keys() }
    }

    fn sink() -> BoxedSink {
        BoxedSink::new(|_sample: &dyn SampleView| {})
    }

    fn reply_sink() -> BoxedReplySink {
        BoxedReplySink::new(|_reply: &dyn ReplyView| {}, |_rid: RequestId| {})
    }

    /// An observer of table-set subscriptions counted `subscribers` rows of that set under
    /// `limits`, its keys counted against `budget`.
    fn counted_observer(
        subscribers: usize,
        budget: &'static KeyBudget,
        limits: &SessionLimits,
    ) -> SlotObserverOf<TableSinks, OnUse> {
        let rows = TableRows {
            subscribers,
            ..TableRows::default()
        };
        SlotObserverOf::<TableSinks, OnUse>::counted(keys_of(budget), rows, limits)
            .expect("the build's limits admit the build's watchers")
    }

    /// The table set of an on-use observer holds the rows its count gives it and takes nothing
    /// before its first subscription: one row counted, the second subscription is refused as a full
    /// table, and the pattern of the first is counted against the budget. Turned red by an observer
    /// whose tables are made with the build's bound rather than the counts it is handed, or are not
    /// handed the budget.
    #[test]
    fn an_on_use_observer_holds_the_subscriptions_its_count_gives_it() {
        let budget = budget(256);
        let mut observer = counted_observer(1, budget, &SessionLimits::defaults());
        assert!(!observer.tables.subscribers().holds_rows());
        observer
            .tables
            .declare_subscriber("demo/a", Locality::Any, KeyForm::default(), sink())
            .expect("the one row is free");
        assert!(observer.tables.subscribers().holds_rows());
        let refused = observer
            .tables
            .declare_subscriber("demo/b", Locality::Any, KeyForm::default(), sink())
            .expect_err("one row was counted");
        assert!(matches!(refused.why, RegisterError::TableFull));
        assert!(observer.tables.has_local_matching("demo/a"));
        assert!(budget.counts().used > 0, "the pattern is counted");
    }

    /// The watchers' lists of an on-use observer hold the session's `MAX_DECL_OBSERVERS` rows each,
    /// not the build's: lowered to one, a second watcher is refused on each plane. Turned red by
    /// lists made with the build's bound rather than the session's count.
    #[cfg(feature = "declare-subscriber")]
    #[test]
    fn on_use_watcher_lists_hold_the_sessions_count_and_refuse_one_more() {
        use crate::decl_sink::BoxedDeclSink;
        use crate::limit_binding::Quota;

        /// An observer whose watchers are boxed closures, its subscriptions kept in the session's
        /// one table set.
        struct WatchedSinks;

        impl ObserverSinks for WatchedSinks {
            type Subscriber = BoxedSink;
            type SubscriberId = crate::session_tables::SubscriberHandle;
            type QueryableId = crate::session_tables::QueryableHandle;
            type LivelinessSubscriberId = crate::session_tables::LivelinessSubscriberHandle;
            type Delivery = ();
            type Tables<P: Storage> = SessionTables<super::lent_tests::BoxedRows, P>;
            type Queryable = NoSink;
            type LivelinessSubscriber = NoSink;
            type Declared = BoxedDeclSink;
            type Undeclared = crate::decl_sink::BoxedUndeclSink;
        }

        let mut lowered = SessionLimits::defaults();
        // A build whose value is one, or whose domain holds its value alone, has no lower one.
        if crate::caps::MAX_DECL_OBSERVERS < 2
            || lowered
                .select_max_decl_observers(Quota::at_most(1))
                .is_err()
        {
            return;
        }
        let mut observer = SlotObserverOf::<WatchedSinks, OnUse>::counted(
            keys_of(budget(64)),
            Default::default(),
            &lowered,
        )
        .expect("one watcher is under the build's");
        observer
            .remote_subscribers
            .on_subscriber_declared_sink(BoxedDeclSink::new(|_| {}))
            .expect("within the row");
        assert_eq!(
            observer
                .remote_subscribers
                .on_subscriber_declared_sink(BoxedDeclSink::new(|_| {})),
            Err(RegisterError::TableFull)
        );
        #[cfg(feature = "declare-queryable")]
        {
            observer
                .remote_queryables
                .on_queryable_declared_sink(BoxedDeclSink::new(|_| {}))
                .expect("within the row");
            assert_eq!(
                observer
                    .remote_queryables
                    .on_queryable_declared_sink(BoxedDeclSink::new(|_| {})),
                Err(RegisterError::TableFull)
            );
        }
        #[cfg(feature = "liveliness-token")]
        {
            observer
                .liveliness
                .on_token_declared_sink(BoxedDeclSink::new(|_| {}))
                .expect("within the row");
            assert_eq!(
                observer
                    .liveliness
                    .on_token_declared_sink(BoxedDeclSink::new(|_| {})),
                Err(RegisterError::TableFull)
            );
        }
    }

    /// The requesters of one face of the on-use policy, with the heap profile's reply sinks.
    type Counting = Requesters<BoxedReplySink, BoxedReplySink, OnUse>;

    /// Hold query `rid` pending in `requesters`, accepting a reply on any key.
    fn hold(requesters: &mut Counting, rid: RequestId) -> Result<ReplyHandle, RegisterError> {
        requesters
            .replies
            .register_sink(rid, 1, None, ReplyAcceptance::Any, reply_sink())
    }

    /// Two pending queries counted: the third get is refused as a full table and the row its end
    /// gives back holds the next; a get gated on its keyexpr counts the key against the budget and
    /// gives it back when it ends. Turned red by requesters made with the build's bound rather than
    /// their count, or not handed the budget (a gated get is then refused).
    #[test]
    fn on_use_requesters_refuse_a_get_past_their_count_and_count_its_key() {
        use crate::key_arena::block_bytes;
        let budget = budget(256);
        let rows = RequesterRows {
            queries: 2,
            liveliness_gets: 1,
        };
        let mut requesters = Counting::counted(keys_of(budget), rows, &SessionLimits::defaults());
        hold(&mut requesters, 1).expect("a row is free");
        requesters
            .replies
            .register_sink(
                2,
                1,
                None,
                ReplyAcceptance::Matching("demo/q/2"),
                reply_sink(),
            )
            .expect("the last row is free and the budget has room for the key");
        assert_eq!(
            budget.counts().used,
            block_bytes("demo/q/2".len()).expect("short"),
            "the gated get's key is counted"
        );
        assert!(!requesters.replies.has_room(), "both rows hold a query");
        assert!(matches!(
            hold(&mut requesters, 3),
            Err(RegisterError::TableFull)
        ));
        assert_eq!(requesters.replies.len(), 2, "the refusal held nothing");
        assert!(requesters.replies.unregister(2));
        assert_eq!(budget.counts().used, 0, "the get's end gave its key back");
        hold(&mut requesters, 3).expect("the row given back holds the next");
    }

    /// A face's liveliness snapshots of the on-use policy hold their count: one counted, the second
    /// is refused, and a drain of the markers keeps the rows. Turned red by a registry made with the
    /// build's bound rather than its count.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn on_use_liveliness_gets_hold_their_count() {
        if crate::caps::MAX_PENDING_LIVELINESS_GETS < 2 {
            return;
        }
        let rows = RequesterRows {
            queries: 1,
            liveliness_gets: 1,
        };
        let mut requesters =
            Counting::counted(keys_of(budget(64)), rows, &SessionLimits::defaults());
        let gets = &mut requesters.liveliness_gets;
        assert_eq!(gets.register(7, Some(10), reply_sink()), Ok(true));
        assert!(gets.register(8, None, reply_sink()).is_err());
        assert_eq!(gets.sweep_timed_out(11), 1);
        let drained: std::vec::Vec<u64> = gets.take_finalized().into_iter().collect();
        assert_eq!(drained, std::vec![7]);
        assert_eq!(
            gets.register(9, None, reply_sink()),
            Ok(true),
            "the drain kept the rows"
        );
    }
}
