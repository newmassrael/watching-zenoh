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

use crate::bounded::{LendRefused, Profile, Storage};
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
use crate::entity_ids::{EntityIdSource, OwnEntityIds};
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
use crate::response_sink::{DeclareReplySink, LivelinessGetPrune, ResponseSink};
#[cfg(feature = "alloc")]
use crate::session_tables::TableRows;
use crate::session_tables::{RowCallbacks, SessionTables};
use crate::sink::{SampleDelivery, SampleSink};
#[cfg(all(feature = "alloc", feature = "switchboard"))]
use crate::switchboard::{EventInjector, SwitchboardRegistry};
#[cfg(wz_lent_records)]
use crate::wireexpr_resolve::ComposeRoom;

/// The requester-side registries of ONE session: the pending `z_get`s and, with
/// `liveliness-get`, the pending liveliness snapshots. Written by the
/// application when it asks and completed by the peer's answer, and keyed by
/// request and interest ids this session minted, so two sessions' ids collide in
/// one registry: each session has its own, placed beside its slot by whoever owns
/// the session.
///
/// `P` is the storage of both registries: the build's [`Profile`], or the policy of the session
/// that holds them, a region's that places them by their description ([`Requesters::places`]) or
/// the on-use policy's.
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

/// How many rows each registry of [`Requesters`] holds: the values of their limits the session's
/// open resolved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RequesterRows {
    /// The pending queries (`MAX_PENDING_QUERIES`).
    pub queries: usize,
    /// The pending liveliness snapshots (`MAX_PENDING_LIVELINESS_GETS`); lent none in a build
    /// without `liveliness-get`.
    pub liveliness_gets: usize,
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
    /// The description of requesters at `at`: each registry's lines, and the queries' handle to the
    /// key arena. The registries are written as [`Default`] makes them before they are placed or
    /// lent, and held to the session's limits after ([`Self::limit_to`]).
    pub const fn places(at: usize) -> crate::bounded::RegionLines<REQUESTER_LINES> {
        let lines = crate::bounded::RegionLines::EMPTY.with(
            &ReplyRegistry::<R, P>::places(at.wrapping_add(core::mem::offset_of!(Self, replies))),
            0,
        );
        #[cfg(feature = "liveliness-get")]
        let lines = lines.with(
            &LivelinessGetRegistry::<G, P>::places(
                at.wrapping_add(core::mem::offset_of!(Self, liveliness_gets)),
            ),
            0,
        );
        lines
    }
}

#[cfg(all(test, feature = "alloc"))]
mod requester_description_tests {
    use super::{Requesters, REQUESTER_LINES};
    use crate::bounded::Lent;
    use crate::caps;
    use crate::reply_sink::BoxedReplySink;

    /// Requesters of the lent policy: a region's own requesters hold no table of any byte, so a
    /// description lends a lent table's.
    type LentRequesters = Requesters<BoxedReplySink, BoxedReplySink, Lent>;

    /// The requesters' description names the pending queries' rows at the build's bound, the
    /// snapshots' two tables where the build keeps them, and one handle to the key arena, each
    /// table inside the requesters. Turned red by a line of the wrong bound, a missing table, or a
    /// table placed outside the requesters.
    #[test]
    fn requesters_describe_each_registrys_table_inside_them() {
        const AT: usize = 64;
        const END: usize = AT + core::mem::size_of::<LentRequesters>();
        let lines = LentRequesters::places(AT);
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
        for line in seqs {
            assert!(
                (AT..END).contains(&(line.seq as usize)),
                "a table lies in the requesters"
            );
        }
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
    /// No query pending. Of the region policy, a requester placed no rows, which refuses every get.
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

    /// One record lent where its frame lies, into the pending snapshots, then the pending gets,
    /// the peer's keys resolved through `peer_table`: a dispatch that tells the record's kind hands
    /// here a Declare, a Response or a ResponseFinal alone. A requester side that holds no pending
    /// get takes nothing of it.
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

impl<R: ReplySink, G: ReplySink, P: crate::bounded::SeqsGrow> RequesterTables
    for Requesters<R, G, P>
{
    #[cfg(feature = "liveliness-get")]
    fn claims(&self, interest_id: u64) -> bool {
        self.liveliness_gets.has_pending(interest_id)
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

    #[cfg(feature = "liveliness-get")]
    fn has_finalized(&self) -> bool {
        false
    }

    #[cfg(feature = "liveliness-get")]
    fn drain_prunes<S: LivelinessGetPrune>(&mut self, _sink: &S) {}
}

/// The calls a table of pending gets answers where a session keeps one (`Requesters::counted`,
/// [`Requesters::clear`]), answered for a session that asks nothing, so the session's code that
/// counts and empties its requester side is the same for both.
impl NoRequesters {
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
    /// subscribers by the caller (`RemoteTokens::take_token_view`).
    pub tokens: bool,
    /// Every `Declare` of an owned frame, dispatched to the planes that tell what a peer declares
    /// one message at a time by the caller (`SlotObserverOf::dispatch_declare_message`), so a
    /// room the caller hands out after each message holds no more than one message makes.
    pub declares: bool,
}

/// [`TakenAhead`] with what the entry point itself says of the answers to the pending gets and
/// snapshots, taken ahead by a caller of the planes beside the subscribers.
#[cfg(wz_lent_records)]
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
/// queryables, tokens and liveliness subscribers): the build's [`Profile`], or the
/// policy of the region that places the observer by its description
/// ([`SlotObserverOf::places`]), the declaration watchers' lists among them. What a peer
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
    /// Where a key of any of the session's peers that has to be composed is, while the peer's
    /// record is read: the session's one, however many faces it holds. Whoever holds the session
    /// exclusively lends it to one record at a time, beside [`Self::tables`] and the peer's side.
    // Last: a key's whole text before the others would put them out of a short displacement.
    pub room: P::Compose,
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
    /// Whether the half is one face's own (`SlotObserverOf::keep_to_one_face`): its rows hear one
    /// peer's table, so a token's news is told under the id that peer gave the token. A half the
    /// faces of a node may share names a key by `0`, the id its history replay tells it under.
    one_face: bool,
}

#[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
impl TokenHolders {
    const fn new() -> Self {
        Self {
            held: alloc::collections::BTreeMap::new(),
            one_face: false,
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

    fn token_id_told(&self, token_id: u64) -> u64 {
        if self.holders.one_face {
            token_id
        } else {
            0
        }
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
    /// (`SlotObserverOf::dispatch_declare_record`) names a context that takes none.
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

/// The count the heap profile's tables of one session number from: one their subscriber table and
/// their queryable registry share, so neither declares under an id the other holds, or the node's
/// own where the session is a face of a node whose faces share one half
/// ([`RegistryTables::number_from`]). A target with no shared pointer or no 64-bit atomics gives
/// each table a count of its own.
#[cfg(all(feature = "alloc", target_has_atomic = "ptr", target_has_atomic = "64"))]
pub type SessionEntityIds = alloc::sync::Arc<crate::entity_ids::NodeIds>;

/// The count the heap profile's tables of one session number from: on a target with no shared
/// pointer or no 64-bit atomics, a count of each table's own.
#[cfg(all(
    feature = "alloc",
    not(all(target_has_atomic = "ptr", target_has_atomic = "64"))
))]
pub type SessionEntityIds = OwnEntityIds;

#[cfg(feature = "alloc")]
impl ObserverSinks for HeapSinks {
    type Subscriber = crate::sink::BoxedSink;
    type SubscriberId = SubscriptionId;
    type QueryableId = crate::query::QueryableId;
    type LivelinessSubscriberId = u64;
    type Delivery = ();
    type Tables<P: Storage> = RegistryTables<
        Self::Subscriber,
        Self::Queryable,
        Self::LivelinessSubscriber,
        P,
        SessionEntityIds,
    >;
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
    fn deliver(&mut self, _sample: &crate::sink::SampleRef<'_>) {
        match *self {}
    }
}

impl QuerySink for NoSink {
    fn handle(
        &mut self,
        _query: &crate::query_sink::QueryRef<'_>,
        _out: &mut dyn crate::query_sink::ReplyOut,
    ) {
        match *self {}
    }
}

impl DeclSink for NoSink {
    const OBSERVES: bool = false;

    type Own = ();

    fn on_declared(&mut self, _decl: &dyn crate::decl_sink::DeclView) {
        match *self {}
    }
}

impl UndeclSink for NoSink {
    const OBSERVES: bool = false;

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
    /// their own on a stack: the largest value this holds is one table. Of the region policy they
    /// were placed no rows, and refuse every registration; a region's description places the ones a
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

    /// Whether a peer's declaration of `kind` on `key` can move what these tables read the peers'
    /// declarations for: a verdict or a listener of one of their write filters, whose key it
    /// meets. Tables that keep no write filter read nothing of them here; ones that do not say
    /// are read as watching every key.
    fn watches_declared(&self, kind: crate::declare::remote::DeclKind, key: &str) -> bool {
        let _ = (kind, key);
        true
    }

    /// How many times the filters [`Self::watches_declared`] reads moved: an answer of it stands
    /// under one count. Tables that do not count them are read at each declaration.
    fn filter_moves(&self) -> crate::declare::remote::FilterMoves {
        crate::declare::remote::FilterMoves::UNCOUNTED
    }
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

    /// The queryables lent to be asked ([`Self::queries_mut`]).
    #[cfg(feature = "query-queryable")]
    type QueriesMut<'a>: LocalQueryables<Sink = Sink, RowId = Id>
    where
        Self: 'a;

    /// The queryables to ask, with our own id space beside them where the tables hold the key
    /// expressions the session declared: a peer's query names its key through the one while the
    /// other is asked, so the two are borrowed apart. Tables that keep no queryable hand queryables
    /// of which none is reached, so a peer's query is ended as one no queryable answers.
    #[cfg(feature = "query-queryable")]
    fn queries_mut(
        &mut self,
    ) -> (
        Option<crate::wireexpr_resolve::OwnSpace<'_, Self::QueryOwnPolicy>>,
        Self::QueriesMut<'_>,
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

    /// The liveliness subscribers lent to be told ([`Self::liveliness_mut`]).
    #[cfg(feature = "liveliness-subscriber")]
    type LivelinessMut<'a>: LocalLivelinessSubscribers<Sink = Sink, RowId = Id>
    where
        Self: 'a;

    /// The liveliness subscribers to tell where the tables keep them, with our own id space beside
    /// them where the tables hold the key expressions the session declared: a peer's token names
    /// its key through the one while the other is told, so the two are borrowed apart.
    #[cfg(feature = "liveliness-subscriber")]
    fn liveliness_mut(
        &mut self,
    ) -> (
        Option<crate::wireexpr_resolve::OwnSpace<'_, Self::LivelinessOwnPolicy>>,
        Option<Self::LivelinessMut<'_>>,
    );
}

/// An [`ObserverTables`] of the on-use policy, whose zero bytes are tables of the build's bound and
/// no row, counted where they lie, each table taking its memory at its first row
/// ([`SlotObserverOf::count_at`]).
#[cfg(feature = "alloc")]
pub trait CountedTables: ObserverTables + crate::bounded::ZeroEmpty {
    /// What the tables are counted by: how many rows of each kind.
    type Rows;

    /// Count tables of no entity, each held to at most the rows `rows` states, under the build's
    /// bound, their keys counted against `keys`, the session's key budget. Nothing is taken, so
    /// nothing is refused.
    fn count_to(&mut self, keys: crate::on_use::BudgetKeys, rows: Self::Rows);
}

/// The application's tables of the storage policies: the subscriber table, the queryable registry,
/// the liveliness subscribers' table and the session's own tokens, each the record of its kind.
/// `S` is a subscription's sink, `Q` a queryable's, `L` a liveliness subscriber's.
pub struct RegistryTables<S, Q, L: LivelinessSampleSink, P: Storage = Profile, I = OwnEntityIds> {
    /// The local subscriptions.
    pub subscribers: SubscriberTable<S, P, I>,
    /// The local queryables.
    #[cfg(feature = "query-queryable")]
    pub queryables: QueryableRegistry<Q, P, I>,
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

impl<S, Q, L: LivelinessSampleSink, P: Storage, I: EntityIdSource + Clone>
    RegistryTables<S, Q, L, P, I>
{
    /// Number the subscriber table and the queryable registry from `ids` from here on: what a
    /// node whose faces share one half gives the half, so that its subscribers and queryables are
    /// declared under the ids the node numbers everything else by. Given before the tables declare
    /// anything ([`SubscriberTable::number_from`]).
    pub fn number_from(&mut self, ids: I) {
        #[cfg(feature = "query-queryable")]
        self.queryables.number_from(ids.clone());
        self.subscribers.number_from(ids);
    }
}

/// The subscriptions are the subscriber table's: every read is its own.
impl<S, Q, L: LivelinessSampleSink, P: Storage, I: EntityIdSource> LocalSubscribers
    for RegistryTables<S, Q, L, P, I>
{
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

    fn take_entity_id(&mut self) -> Option<u32> {
        LocalSubscribers::take_entity_id(&mut self.subscribers)
    }

    fn give_back_entity_id(&mut self, id: u32) {
        LocalSubscribers::give_back_entity_id(&mut self.subscribers, id);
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

/// The subscriber table and the queryable registry number from clones of one source
/// ([`EntityIdSource`]): a shared count, where the source is one, numbers both from one space, and
/// an own count gives each its own.
impl<S, Q, L: LivelinessSampleSink, P: Storage, I: EntityIdSource + Clone + Default> ObserverTables
    for RegistryTables<S, Q, L, P, I>
{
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
        // The two tables number from clones of one source.
        let ids = I::default();
        // Each gated statement opens with the path `ptr::write(`, not with the `addr_of_mut!`
        // macro, as `SlotObserverOf::init_in_place` says why.
        // SAFETY: the caller's; each field the list above names is written once through a pointer
        // to it.
        unsafe {
            #[cfg(feature = "query-queryable")]
            ptr::write(
                addr_of_mut!((*at).queryables),
                QueryableRegistry::numbered_by(ids.clone()),
            );
            ptr::write(
                addr_of_mut!((*at).subscribers),
                SubscriberTable::numbered_by(ids),
            );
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

impl<S, Q, L: LivelinessSampleSink, P: Storage, I: EntityIdSource>
    QueryTables<Q, crate::query::QueryableId> for RegistryTables<S, Q, L, P, I>
{
    #[cfg(feature = "query-queryable")]
    type Queryables = QueryableRegistry<Q, P, I>;
    #[cfg(feature = "query-queryable")]
    type QueriesMut<'a>
        = &'a mut QueryableRegistry<Q, P, I>
    where
        Self: 'a;
    #[cfg(feature = "query-queryable")]
    type QueryOwnPolicy = P;

    #[cfg(feature = "query-queryable")]
    fn queryables(&self) -> &QueryableRegistry<Q, P, I> {
        &self.queryables
    }

    #[cfg(feature = "query-queryable")]
    fn queries_mut(
        &mut self,
    ) -> (
        Option<crate::wireexpr_resolve::OwnSpace<'_, P>>,
        &mut QueryableRegistry<Q, P, I>,
    ) {
        (
            LocalSubscribers::own_space(&self.subscribers),
            &mut self.queryables,
        )
    }
}

/// The liveliness subscribers' slots are named by their Interest's id.
impl<S, Q, L: LivelinessSampleSink, P: Storage, I: EntityIdSource> LivelinessTables<L, u64>
    for RegistryTables<S, Q, L, P, I>
{
    #[cfg(feature = "liveliness-subscriber")]
    type LivelinessSubscribers = LivelinessSubscriberTable<L, P>;
    #[cfg(feature = "liveliness-subscriber")]
    type LivelinessMut<'a>
        = &'a mut LivelinessSubscriberTable<L, P>
    where
        Self: 'a;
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

/// The session's one table set keeps no quota of its own: each table's bound is the rows its
/// creator gave it ([`SessionTables::limit_to`]), and a key it cannot
/// keep is refused by the key arena. It reads none of the session's limits: the rows a peer's key
/// reaches are read off the key's plan, kept with the peer's alias ([`SessionTables::read_plan`]).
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

    fn hold_to(&mut self, _limits: &crate::limits::SessionLimits) {}

    fn watches_declared(&self, kind: crate::declare::remote::DeclKind, key: &str) -> bool {
        self.write_filters_meet(kind, key)
    }

    fn filter_moves(&self) -> crate::declare::remote::FilterMoves {
        SessionTables::filter_moves(self)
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
    type QueriesMut<'a>
        = crate::session_tables::OwnQueriesMut<'a, F, P>
    where
        Self: 'a;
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
        Self::QueriesMut<'_>,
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
    type LivelinessMut<'a>
        = crate::session_tables::LivelinessSubscribersMut<'a, F, P>
    where
        Self: 'a;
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
        Option<Self::LivelinessMut<'_>>,
    ) {
        let (own, subscribers) = SessionTables::liveliness_mut(self);
        (Some(own), Some(subscribers))
    }
}

#[cfg(feature = "alloc")]
impl<F: RowCallbacks> CountedTables for SessionTables<F, crate::bounded::OnUse> {
    type Rows = TableRows;

    fn count_to(&mut self, keys: crate::on_use::BudgetKeys, rows: TableRows) {
        SessionTables::<F, crate::bounded::OnUse>::count_to(self, keys, &rows);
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

    /// Keep this half to one face, as an observer made alone keeps its own: a token's news is told
    /// to its rows under the id the face's peer gave the token, as a session that shares no half
    /// tells it, and not under the id `0` a half the faces of a node share names a key by.
    #[cfg(feature = "shared-application-half")]
    pub(crate) fn keep_to_one_face(&mut self) {
        #[cfg(feature = "liveliness-subscriber")]
        {
            self.token_holders.one_face = true;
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
                room: _,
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
            ptr::write(addr_of_mut!((*at).room), Default::default());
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

/// The lines a description holds for one [`SlotObserverOf`] apart from its application tables', at
/// most: three watcher pairs'.
pub const SLOT_OBSERVER_LINES: usize = 3 * crate::decl_sink::DECL_OBSERVER_LINES;

// SAFETY: of the region policy, at all zero bytes: the application tables are `ZeroEmpty` (the
// bound), the room a key is composed in is its policy's (`ComposeInline`, `ZeroEmpty`), each watcher
// table is one of the region policy (`ZeroEmpty`), and the matching sink's place holds no byte. A
// build with the heap's switchboard keeps a registry that is not empty at zero bytes, and has no
// observer of the region policy.
#[cfg(not(all(feature = "alloc", feature = "switchboard")))]
unsafe impl<K: ObserverSinks, M: MatchingReport> crate::bounded::ZeroEmpty
    for SlotObserverOf<K, crate::bounded::Region, M>
where
    K::Tables<crate::bounded::Region>: crate::bounded::ZeroEmpty,
{
}

impl<K: ObserverSinks, P: Storage, M: MatchingReport> SlotObserverOf<K, P, M> {
    /// The bytes one declaration watcher takes in every list of watchers the build keeps, one
    /// list for declarations and one for retractions in each of its tables: what a report of the
    /// session's memory multiplies its `MAX_DECL_OBSERVERS` by.
    pub const WATCHER_ROW_BYTES: usize =
        crate::decl_sink::DeclObserverPair::<K::Declared, K::Undeclared, P>::ROW_BYTES
            .saturating_mul(
                (cfg!(feature = "declare-subscriber") as usize)
                    .saturating_add(cfg!(feature = "declare-queryable") as usize)
                    .saturating_add(cfg!(feature = "liveliness-token") as usize),
            );
}

impl<K: ObserverSinks, P: crate::bounded::Described, M: MatchingReport> SlotObserverOf<K, P, M> {
    /// The description of an observer at `at`, apart from its application tables, which a
    /// description holds by their own type (`SessionTables::places` at the offset of
    /// [`Self::tables`]): the lines of the watchers' lists the build keeps, each pair's handle
    /// with them where its policy's sets lend by one.
    pub const fn places(at: usize) -> crate::bounded::RegionLines<SLOT_OBSERVER_LINES> {
        let lines = crate::bounded::RegionLines::EMPTY;
        #[cfg(feature = "declare-subscriber")]
        let lines = lines.with(
            &RemoteSubscriberTable::<K::Declared, K::Undeclared, P, M>::places(
                at.wrapping_add(core::mem::offset_of!(Self, remote_subscribers)),
            ),
            0,
        );
        #[cfg(feature = "declare-queryable")]
        let lines = lines.with(
            &RemoteQueryableTable::<K::Declared, K::Undeclared, P, M>::places(
                at.wrapping_add(core::mem::offset_of!(Self, remote_queryables)),
            ),
            0,
        );
        #[cfg(feature = "liveliness-token")]
        let lines = lines.with(
            &LivelinessRegistry::<K::Declared, K::Undeclared, P>::places(
                at.wrapping_add(core::mem::offset_of!(Self, liveliness)),
            ),
            0,
        );
        let _ = at;
        lines
    }
}

impl<K: ObserverSinks, P: Storage, M: MatchingReport> SlotObserverOf<K, P, M> {
    /// How many rows each declaration watcher list is given under `limits`: the session's
    /// `MAX_DECL_OBSERVERS`, under the build's. Refused past the build's value. A build that
    /// states no value of it gives its lists no row, as their type holds none.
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
}

#[cfg(feature = "alloc")]
impl<K: ObserverSinks, M: MatchingReport> SlotObserverOf<K, crate::bounded::OnUse, M> {
    /// An observer with nothing registered, made by value as [`Self::count_at`] counts one where it
    /// lies. Refused as it is.
    pub fn counted(
        keys: crate::on_use::BudgetKeys,
        rows: <K::Tables<crate::bounded::OnUse> as CountedTables>::Rows,
        limits: &crate::limits::SessionLimits,
    ) -> Result<Self, LendRefused>
    where
        K::Tables<crate::bounded::OnUse>: CountedTables,
    {
        let mut observer = core::mem::MaybeUninit::<Self>::zeroed();
        // SAFETY: the place is this frame's alone, valid for writes of an observer, aligned for it
        // and of all zero bytes; `count_at` wrote a whole observer there when it answers `Ok`.
        unsafe {
            Self::count_at(
                core::ptr::NonNull::from(&mut observer).cast(),
                keys,
                rows,
                limits,
            )?;
            Ok(observer.assume_init())
        }
    }

    /// The observer at `at`, of all zero bytes, counted where it lies, with nothing registered: its
    /// application tables each held to the rows `rows` states (the tables read their own of them,
    /// [`CountedTables::count_to`]), under the build's bound, taken at each table's first row,
    /// their keys counted against `keys`, the session's key budget, and held to `limits` as
    /// [`SlotObserverOf::limit_to`] holds one. The declaration watchers' lists hold as many rows
    /// each as `limits` admits watchers, taken at each list's first watcher. Refused, nothing
    /// written, only when `limits` admits more watchers than the build: nothing is taken here.
    ///
    /// # Safety
    /// `at` is valid for writes of an observer and aligned for it, its bytes are all zero, and
    /// nothing else reaches it. On `Ok` it holds a whole observer; refused, its bytes are as they
    /// were.
    pub unsafe fn count_at(
        at: core::ptr::NonNull<Self>,
        keys: crate::on_use::BudgetKeys,
        rows: <K::Tables<crate::bounded::OnUse> as CountedTables>::Rows,
        limits: &crate::limits::SessionLimits,
    ) -> Result<(), LendRefused>
    where
        K::Tables<crate::bounded::OnUse>: CountedTables,
    {
        // The rows of a watcher list are the session's `MAX_DECL_OBSERVERS` whatever the policy.
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token"
        ))]
        let watchers = Self::decl_watcher_rows(limits)?;
        let at = at.as_ptr();
        // SAFETY: the caller's: the place is this call's, of all zero bytes. The two fields whose
        // zero bytes are not a value are written first; every other is `ZeroEmpty` (the tables by
        // `CountedTables`, the room and each watcher table of this policy, the matching sink's marker
        // no bytes), so the observer is whole before a reference to it is made.
        unsafe {
            #[cfg(feature = "switchboard")]
            core::ptr::addr_of_mut!((*at).switchboard).write(SwitchboardRegistry::new());
            #[cfg(all(feature = "shared-application-half", feature = "liveliness-subscriber"))]
            core::ptr::addr_of_mut!((*at).token_holders).write(TokenHolders::new());
            let observer = &mut *at;
            observer.tables.count_to(keys, rows);
            #[cfg(feature = "declare-subscriber")]
            observer.remote_subscribers.count_to(watchers);
            #[cfg(feature = "declare-queryable")]
            observer.remote_queryables.count_to(watchers);
            #[cfg(feature = "liveliness-token")]
            observer.liveliness.count_to(watchers);
            observer.limit_to(limits);
        }
        Ok(())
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
    /// What a queryable answers a peer's query is written into `replies` as the queryable makes
    /// it, held to the peer's payload bound ([`PeerTables::reply_bounds`]), and the query's
    /// `Final` after the last of them ([`crate::reply_pass::FinalsAtOnce`]). `requesters` is the
    /// session's own.
    ///
    /// An Interest of the peer is answered into `answers` as it is read: the declarations that
    /// answer it and its `Final`, written where they are made, so nothing of an answer waits for
    /// a drain.
    ///
    /// Returns how many of the event's Pushes no subscription took (`SubscriberPeer::dispatch_record`:
    /// one for a lent Push none took, none for any other event), for a node that says so.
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
        answers: &dyn DeclareReplySink,
        replies: &dyn ResponseSink,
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
            answers,
            replies,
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
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_event_among<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        event: IterationEvent<'_, '_>,
        others: &O,
        taken: TakenAhead,
        answers: &dyn DeclareReplySink,
        replies: &dyn ResponseSink,
    ) -> usize
    where
        K::Delivery: SampleDelivery<K::Subscriber, K::SubscriberId>,
    {
        // What the link reads the build's key table by goes into the tables before anything of
        // its records is read through them.
        #[cfg(feature = "static-key-ids")]
        peers.follow_link(event);
        // A record is taken by its kind, by the planes it names alone; an event that carries no
        // record is no plane's, and a build that lends no record holds nothing in one.
        if let IterationEvent::InPlace(record) = event {
            #[cfg(wz_lent_records)]
            return self.dispatch_record_among(
                cx, peers, requesters, &record, others, taken, answers, replies,
            );
            #[cfg(not(wz_lent_records))]
            let _ = record;
        }
        let _ = (cx, peers, requesters, others, taken, answers, replies);
        0
    }

    /// [`Self::dispatch_event_among`] for one record lent where its frame lies: the subscribers'
    /// side of it (`SubscriberPeer::dispatch_record`), then the one plane its kind names
    /// (`Self::planes_of_record`); an Interest is answered into `answers` as one window
    /// ([`Self::dispatch_interest_record`]). Returns one when the record is a Push no subscription
    /// took, else none.
    #[inline(never)]
    #[cfg(wz_lent_records)]
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_record_among<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        others: &O,
        taken: TakenAhead,
        answers: &dyn DeclareReplySink,
        replies: &dyn ResponseSink,
    ) -> usize
    where
        K::Delivery: SampleDelivery<K::Subscriber, K::SubscriberId>,
    {
        if matches!(record.kind(), crate::driver_loop::RecordKind::Interest) {
            self.dispatch_interest_record(peers, record, answers);
            return 0;
        }
        let mut frame = Default::default();
        let untaken = peers.subscribers.dispatch_record(
            &peers.keys,
            &mut self.tables,
            cx,
            record,
            answers,
            self.room.buffer(&mut frame),
        );
        let taken = Taken {
            replies: false,
            ahead: taken,
        };
        self.planes_of_record(
            cx, peers, requesters, record, others, taken, answers, replies,
        );
        untaken
    }

    /// A Declare lent where its frame lies, for a caller that matched the record's kind once and
    /// hands each kind to its own entry (a Push's sample handed out one subscriber at a time,
    /// `SubscriberPeer::lend_in_place_apart`): the subscribers' side binds the aliases it declares
    /// (`SubscriberPeer::take_key_declare`), which the declaration planes after it resolve
    /// through (`Self::planes_of_record`'s Declare arm), and no sample reaches `cx`, so a
    /// delivery that holds no sample is enough for it. What else the caller took itself it says
    /// with `taken`, as [`Self::dispatch_record_among`] does. Whether the record moved what the
    /// session reads the peer's declarations for: a declaration or an
    /// undeclaration whose key meets none of the session's own write filters moves nothing their
    /// verdicts or listeners read, nor does a token's, nor a Final but the one that ends the peer's
    /// first declarations, nor a key's own record, which no plane is handed.
    #[inline(never)]
    #[cfg(all(wz_lent_records, feature = "codec-declare"))]
    pub fn dispatch_declare_record<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        declare: crate::driver_loop::LentDeclare<'_, '_, '_>,
        others: &O,
        taken: TakenAhead,
    ) -> bool {
        // A key's own record is the aliases' alone: a row keeps the text its key resolved to as it
        // was declared, so an alias bound or unbound after it moves no row. What it says beside
        // its body, that the peer answers Interests, is read of it as of any Declare.
        if declare.of_key() {
            let mut frame = Default::default();
            peers.subscribers.take_key_declare(
                &peers.keys,
                &mut self.tables,
                declare,
                self.room.buffer(&mut frame),
            );
            let interest_id = declare.view().interest_id.as_option().copied();
            return peers.remote.interest_named(interest_id);
        }
        self.declarations_of_record(
            cx,
            peers,
            requesters,
            declare,
            others,
            Taken {
                replies: false,
                ahead: taken,
            },
        )
    }

    /// An Interest lent where its frame lies, for a caller that matched the record's kind once and
    /// hands each kind to its own entry (`Self::dispatch_declare_record`): answered into
    /// `answers` from the session's own subscribers (`SubscriberPeer::take_interest_of_record`),
    /// then by the planes that read an Interest (`Self::planes_of_record`'s Interest arm), each
    /// declaration written where it is made, the whole answer in one window of the writer
    /// ([`DeclareReplySink::begin_answer`]).
    #[inline(never)]
    #[cfg(wz_lent_records)]
    pub fn dispatch_interest_record<T: Storage>(
        &mut self,
        peers: &mut PeerTables<T>,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        answers: &dyn DeclareReplySink,
    ) {
        let opened = answers.begin_answer();
        let mut frame = Default::default();
        peers.subscribers.take_interest_of_record(
            &peers.keys,
            &mut self.tables,
            record,
            answers,
            self.room.buffer(&mut frame),
        );
        self.interests_of_record(peers, record, answers);
        answers.end_answer(opened);
    }

    /// [`Self::dispatch_event_among`] to every plane but the subscribers' and the answers to the
    /// pending gets and snapshots, for a caller that took the subscribers' side of each of the
    /// event's records and handed each answer to its get itself, in their order, before this
    /// (`SubscriberPeer::take_record`, `RequesterTables::dispatch_finals_of`): the planes below
    /// then resolve through the aliases the subscribers' side bound, as they do after it in
    /// [`Self::dispatch_event_among`], and a Final ends its get after its answers. What else the
    /// caller took itself it says with `taken`, as there.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_event_beside_subscribers<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        event: IterationEvent<'_, '_>,
        others: &O,
        taken: TakenAhead,
        answers: &dyn DeclareReplySink,
        replies: &dyn ResponseSink,
    ) {
        // The link's reading of the build's key table, as in `Self::dispatch_event_among`.
        #[cfg(feature = "static-key-ids")]
        peers.follow_link(event);
        // A record is taken by its kind, as in `Self::dispatch_event_among`; an event that carries
        // no record is no plane's.
        if let IterationEvent::InPlace(record) = event {
            #[cfg(wz_lent_records)]
            self.planes_of_record(
                cx,
                peers,
                requesters,
                &record,
                others,
                Taken {
                    replies: true,
                    ahead: taken,
                },
                answers,
                replies,
            );
            #[cfg(not(wz_lent_records))]
            let _ = record;
        }
        #[cfg(not(wz_lent_records))]
        let _ = (cx, peers, requesters, others, taken, answers, replies);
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
            .mapping_spaces_over(&peers.keys, self.tables.own_space());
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
            .mapping_spaces_over(&peers.keys, self.tables.own_space());
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own_tables = &self.tables;
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own = |criterion: &crate::declare::remote::Criterion| {
            Self::own_half(own_tables, others, criterion)
        };
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let face = peers.face_link();
        #[cfg(feature = "declare-subscriber")]
        self.remote_subscribers.dispatch_messages_of_kind(
            crate::table_view::TableViewMut::from_set(
                &mut peers.remote,
                crate::table_view::SetLent::new(&peers.keys, face),
            )
            .into_subscribers(),
            messages,
            peer_table,
            crate::declare::remote::LocalMatch::new(&own),
        );
        #[cfg(feature = "declare-queryable")]
        self.remote_queryables.dispatch_messages_of_kind(
            crate::table_view::TableViewMut::from_set(
                &mut peers.remote,
                crate::table_view::SetLent::new(&peers.keys, face),
            )
            .into_queryables(),
            messages,
            peer_table,
            crate::declare::remote::LocalMatch::new(&own),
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
    /// snapshots, an Interest to the answers of the session's tokens and queryables, written into
    /// `answers`, a reply to the pending gets, and what the queryables answer a Request into
    /// `replies`, and what the caller took itself (`taken`) to none. A Push is the subscribers' alone.
    /// Inlined into each of its calls, so each keeps the one frame the planes' calls are made from.
    #[inline(always)]
    #[cfg(wz_lent_records)]
    #[allow(clippy::too_many_arguments)]
    fn planes_of_record<Q: RequesterTables, O: OtherPeers, T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        requesters: &mut Q,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        others: &O,
        taken: Taken,
        answers: &dyn DeclareReplySink,
        replies: &dyn ResponseSink,
    ) {
        use crate::driver_loop::RecordKind;
        match record.kind() {
            RecordKind::Push => {}
            RecordKind::Request => {
                #[cfg(feature = "query-queryable")]
                self.queries_of_record(cx, peers, record, taken, replies);
            }
            RecordKind::Declare =>
            {
                #[cfg(feature = "codec-declare")]
                if let Some(declare) = record.lent_declare() {
                    let _ =
                        self.declarations_of_record(cx, peers, requesters, declare, others, taken);
                }
            }
            RecordKind::Interest => self.interests_of_record(peers, record, answers),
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
        let _ = (
            &cx,
            &peers,
            &requesters,
            others,
            taken.replies,
            taken.ahead,
            replies,
        );
    }

    /// The planes of an Interest lent where its frame lies after the subscribers' side: the
    /// answers of the session's tokens and of its queryables, each written into `answers` as it is
    /// read off its table, in one window of the writer. A build that answers no peer's Interest
    /// (`interest-answer` off) writes none, as the subscriber plane does.
    #[inline(always)]
    #[cfg(wz_lent_records)]
    fn interests_of_record<T: Storage>(
        &self,
        peers: &PeerTables<T>,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        answers: &dyn DeclareReplySink,
    ) {
        let opened = answers.begin_answer();
        #[cfg(all(feature = "liveliness-token", feature = "interest-answer"))]
        crate::declare::local_token::answer_record(
            self.tables.held_tokens(),
            peers.face_link(),
            record,
            peers
                .subscribers
                .mapping_spaces_over(&peers.keys, self.tables.own_space()),
            answers,
        );
        #[cfg(all(
            feature = "alloc",
            feature = "query-queryable",
            feature = "declare-queryable",
            feature = "interest-answer",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        ))]
        if let Some(interest) = record.interest() {
            peers.queries.answer_queryables_interest(
                interest,
                peers
                    .subscribers
                    .mapping_spaces_over(&peers.keys, self.tables.own_space())
                    .from_sender(record.sender()),
                self.tables.queryables(),
                answers,
            );
        }
        answers.end_answer(opened);
        // Read by the planes the build has, which a build with neither lacks.
        let _ = (peers, record);
    }

    /// The queryables' plane of a Request lent where its frame lies, unless the caller took it
    /// (`TakenAhead::queries`): resolved through both id spaces while the queryables are asked,
    /// so the tables lend the two apart. Each reply is written into `replies` as its queryable
    /// makes it, held to the peer's payload bound, and the query's `Final` after them.
    #[inline(always)]
    #[cfg(all(wz_lent_records, feature = "query-queryable"))]
    fn queries_of_record<T: Storage>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        taken: Taken,
        replies: &dyn ResponseSink,
    ) {
        if taken.ahead.queries {
            return;
        }
        let bounds = peers.reply_bounds();
        // Tables that keep no queryable hand queryables none of which is reached, so a peer's query
        // is ended as one no queryable answers (`QueryTables::queries_mut`).
        let (own, mut queryables) = self.tables.queries_mut();
        let spaces = peers.subscribers.mapping_spaces_over(&peers.keys, own);
        let mut finals = crate::reply_pass::FinalsAtOnce::new(replies);
        let mut pass = crate::reply_pass::ReplyPass::new(
            bounds,
            |parts: &crate::reply_stage::ReplyParts<'_>| replies.send_reply_parts(parts),
        );
        peers
            .queries
            .dispatch_record(&mut queryables, cx, record, spaces, &mut pass, &mut finals);
        let refused = pass.refusals();
        peers.count_reply_refusals(refused);
    }

    /// The queryables' plane of a Request lent where its frame lies, for a caller that takes every
    /// query ahead of the planes (`TakenAhead::queries`), keeps what each owes of its Final itself
    /// (`finals`) and is handed what its queryables answer while the plane runs (`replies`).
    #[cfg(all(wz_lent_records, feature = "query-queryable"))]
    pub fn dispatch_query_record<T: Storage, F: crate::reply_stage::RequestFinals>(
        &mut self,
        cx: &mut K::Delivery,
        peers: &mut PeerTables<T>,
        record: &crate::driver_loop::InPlaceRecord<'_, '_>,
        finals: &mut F,
        replies: &mut dyn crate::reply_stage::StagesReplies,
    ) {
        let (own, mut queryables) = self.tables.queries_mut();
        let spaces = peers.subscribers.mapping_spaces_over(&peers.keys, own);
        peers
            .queries
            .dispatch_record(&mut queryables, cx, record, spaces, replies, finals);
    }

    /// The planes of a Declare lent where its frame lies, in the order the planes of an event take
    /// it: the peer's tokens told to the liveliness subscribers (unless the caller took each
    /// token: `TakenAhead::tokens`), the listeners on what the peer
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
        declare: crate::driver_loop::LentDeclare<'_, '_, '_>,
        others: &O,
        taken: Taken,
    ) -> bool {
        // The planes of the tokens and of the snapshots read a record of any kind.
        #[cfg(any(
            feature = "liveliness-subscriber",
            feature = "liveliness-token",
            feature = "liveliness-get"
        ))]
        let record = declare.record();
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token"
        ))]
        use crate::declare::remote::DeclKind;
        #[cfg(feature = "liveliness-subscriber")]
        {
            #[cfg(feature = "liveliness-get")]
            let claimed = |id: u64| requesters.claims(id);
            #[cfg(not(feature = "liveliness-get"))]
            let claimed = |_: u64| false;
            if !taken.ahead.tokens {
                let (own, subscribers) = self.tables.liveliness_mut();
                let face = peers.face_link();
                let spaces = peers.subscribers.mapping_spaces_over(&peers.keys, own);
                let mut tokens = crate::table_view::TableViewMut::from_set(
                    &mut peers.remote,
                    crate::table_view::SetLent::new(&peers.keys, face),
                )
                .into_tokens();
                match subscribers {
                    Some(mut subscribers) => {
                        #[cfg(feature = "shared-application-half")]
                        let mut subscribers = CountedSubscribers {
                            subs: &mut subscribers,
                            holders: &mut self.token_holders,
                        };
                        tokens.dispatch_record_unclaimed(
                            &mut subscribers,
                            cx,
                            record,
                            spaces,
                            &claimed,
                        )
                    }
                    // Tables that keep no liveliness subscriber still keep the peer's tokens.
                    None => tokens.dispatch_record_unclaimed(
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
        // them: an `M=0` alias names an id WE declared and is answered out of the right table,
        // which is lent for a declaration that names one alone.
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "liveliness-token",
            feature = "liveliness-get",
        ))]
        let peer_table = peers.subscribers.mapping_spaces_over(
            &peers.keys,
            if declare.names_own_space() {
                self.tables.own_space()
            } else {
                None
            },
        );
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own_tables = &self.tables;
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let own = |criterion: &crate::declare::remote::Criterion| {
            Self::own_half(own_tables, others, criterion)
        };
        // Read once: one plane takes a record, and the listeners on tokens a token's alone.
        #[cfg(any(
            all(feature = "declare-subscriber", feature = "declare-queryable"),
            feature = "liveliness-token"
        ))]
        let named = DeclKind::named_by(&declare.view().body);
        // What a Declare says of the peer beside its declaration (an Interest answered, its first
        // declarations ended) is read by the plane that takes it, so one takes every record.
        #[cfg(all(feature = "declare-subscriber", feature = "declare-queryable"))]
        let by_queryables = named == Some(DeclKind::Queryable);
        // One place reads the record into the table of the kind its plane is, the subscribers' and
        // the queryables' being one table's body.
        #[cfg(any(feature = "declare-subscriber", feature = "declare-queryable"))]
        let moved = {
            #[cfg(all(feature = "declare-subscriber", feature = "declare-queryable"))]
            let (kind, table) = if by_queryables {
                (DeclKind::Queryable, &mut self.remote_queryables.0)
            } else {
                (DeclKind::Subscriber, &mut self.remote_subscribers.0)
            };
            #[cfg(all(feature = "declare-subscriber", not(feature = "declare-queryable")))]
            let (kind, table) = (DeclKind::Subscriber, &mut self.remote_subscribers.0);
            #[cfg(all(feature = "declare-queryable", not(feature = "declare-subscriber")))]
            let (kind, table) = (DeclKind::Queryable, &mut self.remote_queryables.0);
            let meets = |key: &str| own_tables.watches_declared(kind, key);
            let mut frame = Default::default();
            table.dispatch_record_of_kind(
                kind,
                &mut peers.remote,
                &peers.keys,
                declare,
                peer_table,
                crate::declare::remote::Reads {
                    local: crate::declare::remote::LocalMatch::new(&own),
                    watches: crate::declare::remote::Watches::new(
                        crate::declare::remote::KeyMeets::new(&meets),
                        own_tables.filter_moves(),
                    ),
                },
                self.room.buffer(&mut frame),
            )
        };
        // A build that keeps no table of a peer's declarations reads none.
        #[cfg(not(any(feature = "declare-subscriber", feature = "declare-queryable")))]
        let moved = false;
        #[cfg(feature = "liveliness-token")]
        if (<K::Declared as DeclSink>::OBSERVES || <K::Undeclared as UndeclSink>::OBSERVES)
            && named == Some(DeclKind::Token)
        {
            #[cfg(feature = "liveliness-get")]
            let claimed = |id: u64| requesters.claims(id);
            #[cfg(not(feature = "liveliness-get"))]
            let claimed = |_: u64| false;
            self.liveliness
                .dispatch_record_unclaimed(record, peer_table, &claimed);
        }
        #[cfg(feature = "liveliness-get")]
        if !taken.replies {
            requesters.dispatch_record(record, peer_table);
        }
        // Read by the planes the build has, which a build with none of them lacks.
        let _ = (&cx, &peers, &requesters, declare, others, taken.ahead);
        moved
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
                    .mapping_spaces_over(&peers.keys, self.tables.own_space()),
            );
        }
    }

    /// Fan an event and answer it in one call: [`Self::dispatch_event`], the answers to the peer's
    /// Interests and the replies and `Final`s of its queries written into `actions` where they
    /// are made, then the liveliness gets that ended pruned through it, which sends nothing: the
    /// shape a session's `on_event` takes.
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
        self.dispatch_event(cx, peers, requesters, event, actions, actions);
        self.drain_get_prunes(requesters, actions);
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
                .mapping_spaces_over(&peers.keys, self.tables.own_space()),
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
                Some(mut subscribers) => {
                    #[cfg(feature = "shared-application-half")]
                    let mut subscribers = CountedSubscribers {
                        subs: &mut subscribers,
                        holders: &mut self.token_holders,
                    };
                    peers
                        .tokens_mut()
                        .flush_on_link_loss_while(&mut subscribers, cx, &mut || true)
                        .0
                }
                None => {
                    peers
                        .tokens_mut()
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
        #[cfg(feature = "liveliness-subscriber")]
        {
            let mut tokens = peers.tokens_mut();
            let (_, subscribers) = self.tables.liveliness_mut();
            match subscribers {
                Some(mut subscribers) => {
                    #[cfg(feature = "shared-application-half")]
                    let mut subscribers = CountedSubscribers {
                        subs: &mut subscribers,
                        holders: &mut self.token_holders,
                    };
                    tokens
                        .flush_on_link_loss_while(&mut subscribers, cx, room)
                        .1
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
            let _ = (cx, peers, room);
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
                    .flush_declarations_on_link_loss_of_kind(
                        peers.remote_subscribers_mut(),
                        crate::declare::remote::LocalMatch::new(&own),
                    ),
            );
        }
        #[cfg(feature = "declare-queryable")]
        {
            dropped = dropped.saturating_add(
                self.remote_queryables
                    .flush_declarations_on_link_loss_of_kind(
                        peers.remote_queryables_mut(),
                        crate::declare::remote::LocalMatch::new(&own),
                    ),
            );
        }
        let _ = (&peers, others);
        dropped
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
    use crate::sink::{BoxedSink, SampleRef};
    use alloc::boxed::Box;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use alloc::vec::Vec;
    use std::sync::{Arc, Mutex};
    use wz_codecs::lent::{Wireexpr, WireexprNonlocal, WireexprVariant};
    use wz_session_core_test_support as fx;

    /// An observer with nothing registered whose application tables are the session's one table set
    /// of the build's policy.
    #[cfg(not(all(feature = "alloc", feature = "heap-tables-refused")))]
    fn observer_of_build<K: super::ObserverSinks>(
    ) -> super::SlotObserverOf<K, crate::built_tables::Built> {
        super::SlotObserverOf::new()
    }

    /// An observer with nothing registered whose application tables are the session's one table set
    /// of the build's policy, counted at the build's bound and held to the default limits.
    #[cfg(all(feature = "alloc", feature = "heap-tables-refused"))]
    fn observer_of_build<K: super::ObserverSinks>(
    ) -> super::SlotObserverOf<K, crate::built_tables::Built>
    where
        K::Tables<crate::built_tables::Built>:
            super::CountedTables<Rows = crate::session_tables::TableRows>,
    {
        super::SlotObserverOf::counted(
            crate::built_tables::budget_keys(),
            crate::built_tables::rows(),
            &crate::limits::SessionLimits::defaults(),
        )
        .expect("the default limits admit the build's watchers")
    }

    type Req = Requesters<BoxedReplySink, BoxedReplySink>;

    fn frame(messages: Vec<NetworkMessage>) -> DriverLoopOutcome {
        DriverLoopOutcome::FramePayload {
            priority: crate::qos::Priority::DEFAULT,
            reliable: true,
            sn: 0,
            messages,
            has_ext: false,
        }
    }

    /// A Push naming id `mapping_id` with `M=0`: the id is in OUR space.
    fn push_own_alias(mapping_id: crate::wire_id::ExprId) -> crate::wire::PushOwned {
        use wz_codecs::lent::Push;
        Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
                    id: mapping_id,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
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
            observer.dispatch_event(
                &mut (),
                &mut peers,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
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
                    BoxedSink::new(move |s: &SampleRef<'_>| {
                        into.lock().unwrap().push(s.keyexpr.to_string());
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
                observer.dispatch_event(
                    &mut (),
                    &mut *peers,
                    &mut *requesters,
                    event,
                    &crate::declare_reply_sink::Unanswered,
                    &crate::declare_reply_sink::Unanswered,
                );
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
                    BoxedSink::new(move |s: &SampleRef<'_>| {
                        into.lock().unwrap().push(s.keyexpr.to_string());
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
                    suffix_len: Some(key.len() as u64).into(),
                    suffix: Some(sce_forge_runtime::codec::Text::try_from(key).unwrap()).into(),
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
        let mut observer =
            crate::slot_observer::tests::observer_of_build::<super::placed_tests::TableSinks>();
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
                BoxedSink::new(move |s: &SampleRef<'_>| {
                    into.lock().unwrap().push(s.keyexpr.to_string());
                }),
            )
            .expect("a table of the build's bound has room");
        let outcome = frame(vec![
            NetworkMessage::Push(Box::new(push_literal("topic/a"))),
            NetworkMessage::Push(Box::new(push_literal("topic/b"))),
        ]);
        crate::driver_loop::deliver_frame(&outcome, |event| {
            observer.dispatch_event(
                &mut (),
                &mut peers,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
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
        let mut observer =
            crate::slot_observer::tests::observer_of_build::<super::placed_tests::TableSinks>();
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
                BoxedSink::new(move |s: &SampleRef<'_>| {
                    into.lock().unwrap().push(s.keyexpr.to_string());
                }),
            )
            .expect("a table of the build's bound has room");
        let undeclared = Push {
            keyexpr: Wireexpr {
                body: WireexprVariant::WireexprLocal(WireexprLocal {
                    id: 9,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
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
            untaken += observer.dispatch_event(
                &mut (),
                &mut peers,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
        });
        assert_eq!(*seen.lock().unwrap(), vec!["topic/a".to_string()]);
        assert_eq!(untaken, 2, "the unmatched key and the undeclared id");
        let mut untaken = 0;
        crate::driver_loop::deliver_frame(&frame(vec![]), |event| {
            untaken += observer.dispatch_event(
                &mut (),
                &mut peers,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
        });
        assert_eq!(untaken, 0, "a frame of no Push");
    }

    /// A publication's Request, a Put or a Del body, is handed to the subscribers its key reaches
    /// as its Push is, and counts as no Push left untaken whoever subscribes to its key: zenoh-pico
    /// counts none, and the count a node reports moves for the Pushes no subscription took alone.
    /// Turned red by a subscriber side that answers a publication with the count of the Push it
    /// reads it as.
    #[cfg(all(
        feature = "codec-request",
        feature = "request-put-del",
        feature = "rx-push",
        feature = "storage-profile"
    ))]
    #[test]
    fn the_slot_fan_counts_no_publications_request_as_an_untaken_push() {
        use crate::network_message::request_publication::request_of;
        use crate::session_tables::KeyForm;
        let mut observer =
            crate::slot_observer::tests::observer_of_build::<super::placed_tests::TableSinks>();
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
                BoxedSink::new(move |s: &SampleRef<'_>| {
                    into.lock().unwrap().push(s.keyexpr.to_string());
                }),
            )
            .expect("a table of the build's bound has room");
        let outcome = frame(vec![
            NetworkMessage::Request(Box::new(request_of(1, push_literal("topic/a")))),
            NetworkMessage::Request(Box::new(request_of(2, push_literal("topic/b")))),
            NetworkMessage::Push(Box::new(push_literal("topic/c"))),
        ]);
        let mut untaken = 0;
        crate::driver_loop::deliver_frame(&outcome, |event| {
            untaken += observer.dispatch_event(
                &mut (),
                &mut peers,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
        });
        assert_eq!(*seen.lock().unwrap(), vec!["topic/a".to_string()]);
        assert_eq!(
            untaken, 1,
            "the Push alone, not the publication nobody took"
        );
    }

    /// A session that asks nothing holds its requesters as [`NoRequesters`], of no size, and the
    /// fan delivers a peer's Push beside them as it does beside real ones: the matching key once,
    /// another key not at all. Nothing is then staged for a drain to send.
    #[test]
    fn the_slot_fan_delivers_a_peers_push_beside_no_requesters() {
        use crate::session_tables::KeyForm;
        assert_eq!(core::mem::size_of::<NoRequesters>(), 0);
        let mut observer =
            crate::slot_observer::tests::observer_of_build::<super::placed_tests::TableSinks>();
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
                BoxedSink::new(move |s: &SampleRef<'_>| {
                    into.lock().unwrap().push(s.keyexpr.to_string());
                }),
            )
            .expect("a table of the build's bound has room");
        let outcome = frame(vec![
            NetworkMessage::Push(Box::new(push_literal("topic/a"))),
            NetworkMessage::Push(Box::new(push_literal("topic/b"))),
        ]);
        crate::driver_loop::deliver_frame(&outcome, |event| {
            observer.dispatch_event(
                &mut (),
                &mut peers,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
        });
        assert_eq!(*seen.lock().unwrap(), vec!["topic/a".to_string()]);
    }

    /// A delivery context that records the handle of each row it is handed and calls no row.
    #[derive(Default)]
    struct HandleLog(Vec<crate::session_tables::SubscriberHandle>);

    impl SampleDelivery<BoxedSink, crate::session_tables::SubscriberHandle> for HandleLog {
        fn deliver(
            &mut self,
            id: crate::session_tables::SubscriberHandle,
            _row: crate::sink::RowAccess<'_, BoxedSink>,
            _sample: &SampleRef<'_>,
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
            _query: &crate::query_sink::QueryRef<'_>,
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
        type Tables<P: Storage> = SessionTables<super::placed_tests::BoxedRows, P>;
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
        let mut observer = crate::slot_observer::tests::observer_of_build::<LoggedTableSinks>();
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
                BoxedSink::new(move |_s: &SampleRef<'_>| {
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
            observer.dispatch_event(
                &mut log,
                &mut peers,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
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
        let wire = fx::stamped(fx::declare(fx::decl_subscriber(9, 0, Some("home/sub"))))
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
            &crate::declare_reply_sink::Unanswered,
            &crate::declare_reply_sink::Unanswered,
        );
        assert_eq!(
            *f.declared.lock().unwrap(),
            vec!["home/sub".to_string()],
            "the peer's subscriber is told once"
        );
    }

    /// Dispatch `record` to `f`'s observer, through every plane.
    #[cfg(all(
        feature = "alloc",
        feature = "rx-control",
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-subscriber"
    ))]
    fn take(f: &mut Fixture, record: &crate::driver_loop::InPlaceRecord<'_, '_>) {
        f.observer.dispatch_record_among(
            &mut (),
            &mut f.peers,
            &mut f.requesters,
            record,
            &NoOtherPeers,
            TakenAhead::default(),
            &crate::declare_reply_sink::Unanswered,
            &crate::declare_reply_sink::Unanswered,
        );
    }

    /// Dispatch `declare` as the walk of a group's records hands it from the member tagged
    /// `sender`.
    #[cfg(all(
        feature = "alloc",
        feature = "rx-control",
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-subscriber"
    ))]
    fn take_from_member(
        f: &mut Fixture,
        sender: u64,
        declare: &crate::transport_profile::owned::DeclareOwned,
    ) {
        let wire = declare
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let mut declare = wz_codecs::declare::DeclareView::decode(
            &mut sce_forge_runtime::codec::SceCursor::new(&wire),
        )
        .expect("it decodes");
        crate::multicast_member_scope::scope(sender, &mut declare);
        let record = crate::driver_loop::InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Declare(&declare),
            true,
            0,
            crate::qos::Priority::DEFAULT,
        )
        .sent_by(sender);
        take(f, &record);
    }

    /// Hand `f`'s observer the undeclaration of each of `rows`, as an observer told a departure
    /// does: each one's kind, id and sender.
    #[cfg(all(
        feature = "alloc",
        feature = "rx-control",
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-subscriber"
    ))]
    fn retract(
        f: &mut Fixture,
        mut rows: crate::multicast_member_scope::MemberRows,
    ) -> Vec<(&'static str, u64, u64)> {
        use wz_codecs::declare::DeclareViewVariant as V;
        let mut retracted = Vec::new();
        while let Some(retraction) = rows.next_in(&f.peers) {
            retraction.lend(|record| {
                let (kind, id) = match &record.declare().expect("a Declare").body {
                    V::CodecZenohUndeclSubscriber(u) => ("subscriber", u.id),
                    V::CodecZenohUndeclQueryable(u) => ("queryable", u.id),
                    V::CodecZenohUndeclToken(u) => ("token", u.id),
                    V::CodecZenohUndeclKexpr(u) => ("keyexpr", u.id),
                    _ => panic!("a retraction is an undeclaration"),
                };
                retracted.push((kind, id, record.sender()));
                take(f, &record);
            });
        }
        retracted
    }

    /// Two members of a group that declare under one id hold two declarations, and each member's
    /// undeclaration ends its own. Turned red by rows keyed by the id alone.
    #[cfg(all(
        feature = "alloc",
        feature = "rx-control",
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-subscriber"
    ))]
    #[test]
    fn two_members_one_id_stay_two_declarations() {
        let mut f = fixture(false);
        for (sender, key) in [(1, "home/one"), (2, "home/two")] {
            let declare = fx::stamped(fx::declare(fx::decl_subscriber(2, 0, Some(key))));
            take_from_member(&mut f, sender, &declare);
        }
        assert_eq!(
            f.peers.remote_subscribers().declared_count(),
            2,
            "one id, two rows"
        );
        take_from_member(
            &mut f,
            1,
            &fx::stamped(fx::declare(fx::undecl_subscriber(2))),
        );
        assert_eq!(
            f.peers.remote_subscribers().declared_count(),
            1,
            "the other member's stays"
        );
        let first = crate::multicast_member_scope::MemberRows::of(1);
        assert!(retract(&mut f, first).is_empty(), "undeclared already");
        let second = crate::multicast_member_scope::MemberRows::of(2);
        assert_eq!(
            retract(&mut f, second),
            [("subscriber", (2 << 32) | 2, 2)],
            "the departure of the other ends its own"
        );
        assert_eq!(f.peers.remote_subscribers().declared_count(), 0);
    }

    /// What a departed member still has declared is retracted kind by kind (its subscribers, its
    /// queryables, its tokens, its keyexprs), each kind's ids in ascending order, an id declared
    /// twice once and one it undeclared not at all; another member's stay, until the group's link
    /// takes every member's. A group that keeps no member apart has none to walk. Turned red by a
    /// walk out of order (`DeclKind::next`, the least id of `MemberRows::first`), or one that
    /// reads past the member's ids (`MemberRows::of`'s range).
    #[cfg(all(
        feature = "alloc",
        feature = "rx-control",
        feature = "session-multicast",
        feature = "codec-declare",
        feature = "codec-frame",
        feature = "codec-join",
        feature = "codec-close",
        feature = "storage-profile",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-subscriber"
    ))]
    #[test]
    fn a_departed_member_retracts_kind_by_kind_in_id_order() {
        use crate::multicast_member_scope::MemberRows;
        let subscriber =
            |id| fx::stamped(fx::declare(fx::decl_subscriber(id, 0, Some("home/sub"))));
        let queryable = |id| fx::stamped(fx::declare(fx::decl_queryable(id, 0, Some("home/ask"))));
        let keyexpr = |id: u64| fx::stamped(fx::declare(fx::decl_kexpr(id, "home/key")));
        let mut f = fixture(false);
        for declare in [
            keyexpr(9),
            fx::stamped(fx::declare(fx::decl_token(4, 0, Some("home/alive")))),
            subscriber(5),
            queryable(3),
            subscriber(2),
            subscriber(5),
            queryable(1),
            fx::stamped(fx::declare(fx::undecl_queryable(3))),
            keyexpr(6),
            keyexpr(8),
            fx::stamped(fx::declare(fx::undecl_kexpr(8))),
        ] {
            take_from_member(&mut f, 1, &declare);
        }
        for declare in [subscriber(2), keyexpr(6)] {
            take_from_member(&mut f, 2, &declare);
        }
        assert!(
            retract(&mut f, MemberRows::of(0)).is_empty(),
            "0 is no member"
        );
        let id = |sender: u64, id: u64| (sender << 32) | id;
        assert_eq!(
            retract(&mut f, MemberRows::of(1)),
            [
                ("subscriber", id(1, 2), 1),
                ("subscriber", id(1, 5), 1),
                ("queryable", id(1, 1), 1),
                ("token", id(1, 4), 1),
                ("keyexpr", 6, 1),
                ("keyexpr", 9, 1),
            ]
        );
        assert!(retract(&mut f, MemberRows::of(1)).is_empty(), "once");
        assert_eq!(
            retract(&mut f, MemberRows::of_every_member()),
            [("subscriber", id(2, 2), 2), ("keyexpr", 6, 2)],
            "the link's loss ends the other member's, and no declaration of a link's peer"
        );
    }

    /// A Declare's own entry answers whether it moved what the session reads the peer's
    /// declarations for: a subscriber on a key none of the session's write filters
    /// meets moves nothing, nor does its undeclaration; one on a key a publisher's filter meets
    /// moves it, as does its undeclaration; a key's own declaration and undeclaration move nothing,
    /// though a filter meets the key, and so do a token's; and the first record that tells the peer
    /// answers Interests moves it, whatever it declares.
    /// The CONTROL is the subscriber on a key the filter meets. Turned red by an entry that answers
    /// a move whatever key it read, tables that read every key as met
    /// (`SessionTables::write_filters_meet`), or a filter declared that moves no count
    /// (`SessionTables::filter_moves`), or a declaration naming a key of our own space handed none
    /// of it (`LentDeclare::names_own_space`, `LentDeclare::declares_under_an_id`), or a key's
    /// record handed to the planes (`SlotObserverOf::dispatch_declare_record` without its return),
    /// or returned before its alias is bound.
    // The key the filter meets is a pattern.
    #[cfg(all(feature = "rx-control", feature = "keyexpr-wildcard-single"))]
    #[test]
    fn a_declares_own_entry_moves_the_filters_only_where_its_key_meets_one() {
        use crate::session_tables::Plane;
        use wz_codecs::decl_kexpr::DeclKexprView;
        use wz_codecs::decl_subscriber::DeclSubscriberView;
        use wz_codecs::declare::{DeclareView, DeclareViewVariant};
        use wz_codecs::undecl_kexpr::UndeclKexprView;
        use wz_codecs::undecl_subscriber::UndeclSubscriberView;
        use wz_codecs::wireexpr::{WireexprView, WireexprViewVariant};
        use wz_codecs::wireexpr_local::WireexprLocalView;
        use wz_codecs::wireexpr_nonlocal::WireexprNonlocalView;
        let mut observer = crate::slot_observer::tests::observer_of_build::<LoggedTableSinks>();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        observer
            .tables
            .declare_write_filter(Plane::Subscribers, "topic/a", false)
            .expect("a table of the build's bound has room");
        let key = |key: &'static str| WireexprView {
            body: WireexprViewVariant::WireexprLocal(WireexprLocalView {
                id: 0,
                suffix_len: Some(key.len() as u64).into(),
                suffix: Some(sce_forge_runtime::codec::Text::try_from(key).unwrap()).into(),
            }),
        };
        let subscriber = |id, on| {
            DeclareViewVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
                id,
                keyexpr: key(on),
                ..Default::default()
            })
        };
        let undeclare = |id| {
            DeclareViewVariant::CodecZenohUndeclSubscriber(UndeclSubscriberView {
                id,
                ..Default::default()
            })
        };
        let mut moves =
            |observer: &mut SlotObserverOf<LoggedTableSinks, crate::built_tables::Built>,
             body,
             interest: Option<u64>| {
                let declare = DeclareView {
                    body,
                    interest_id: interest.into(),
                    ..Default::default()
                };
                let record = crate::driver_loop::InPlaceRecord::of_frame(
                    crate::driver_loop::RecordView::Declare(&declare),
                    true,
                    0,
                    crate::qos::Priority::DEFAULT,
                );
                observer.dispatch_declare_record(
                    &mut HandleLog::default(),
                    &mut peers,
                    &mut requesters,
                    record.lent_declare().expect("a Declare"),
                    &NoOtherPeers,
                    TakenAhead::default(),
                )
            };
        assert!(
            !moves(&mut observer, subscriber(1, "other/b"), None),
            "a key no filter meets"
        );
        assert!(
            moves(&mut observer, subscriber(2, "topic/*"), None),
            "CONTROL: a key the filter meets"
        );
        assert!(
            !moves(&mut observer, undeclare(1), None),
            "the unmet one's undeclaration meets none either"
        );
        assert!(
            moves(&mut observer, undeclare(2), None),
            "the met one's undeclaration moves it"
        );
        let kexpr = |id| {
            DeclareViewVariant::CodecZenohDeclKexpr(DeclKexprView {
                id,
                keyexpr: key("topic/a"),
                ..Default::default()
            })
        };
        assert!(
            !moves(&mut observer, kexpr(9), None),
            "a key's declaration moves no row, though a filter meets the key"
        );
        let unkexpr = DeclareViewVariant::CodecZenohUndeclKexpr(UndeclKexprView {
            id: 9,
            ..Default::default()
        });
        assert!(
            !moves(&mut observer, unkexpr, None),
            "nor does its undeclaration"
        );
        let token = |id| {
            DeclareViewVariant::CodecZenohDeclToken(wz_codecs::decl_token::DeclTokenView {
                id,
                keyexpr: key("topic/a"),
                ..Default::default()
            })
        };
        assert!(
            !moves(&mut observer, token(20), None),
            "a token moves no row, though a filter meets its key"
        );
        let untoken =
            DeclareViewVariant::CodecZenohUndeclToken(wz_codecs::undecl_token::UndeclTokenView {
                id: 20,
                ..Default::default()
            });
        assert!(
            !moves(&mut observer, untoken, None),
            "nor does its undeclaration"
        );
        assert!(
            moves(&mut observer, kexpr(10), Some(5)),
            "the first record that tells the peer answers Interests"
        );
        let on_ten = DeclareViewVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
            id: 6,
            keyexpr: WireexprView {
                body: WireexprViewVariant::WireexprLocal(WireexprLocalView {
                    id: 10,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            ..Default::default()
        });
        assert!(
            moves(&mut observer, on_ten, None),
            "the key was bound: a subscriber named by its id is on the filter's key"
        );
        assert!(
            !moves(&mut observer, subscriber(4, "other/d"), Some(5)),
            "a peer already known to answer them"
        );
        observer
            .tables
            .declare_write_filter(Plane::Subscribers, "other/d", false)
            .expect("a table of the build's bound has room");
        assert!(
            moves(&mut observer, undeclare(4), None),
            "a filter declared since its declaration reads the key again"
        );
        let own = observer
            .tables
            .declare_keyexpr("topic/a")
            .expect("a table of the build's bound has room");
        let ours = DeclareViewVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
            id: 5,
            keyexpr: WireexprView {
                body: WireexprViewVariant::WireexprNonlocal(WireexprNonlocalView {
                    id: own.id,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            ..Default::default()
        });
        moves(&mut observer, ours, None);
        assert!(
            moves(&mut observer, undeclare(5), None),
            "a key named by an id of our own space is the key we declared"
        );
        let scoped = DeclareViewVariant::CodecZenohDeclKexpr(DeclKexprView {
            id: 11,
            keyexpr: WireexprView {
                body: WireexprViewVariant::WireexprLocal(WireexprLocalView {
                    id: own.id,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            ..Default::default()
        });
        moves(&mut observer, scoped, None);
        let on_eleven = DeclareViewVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
            id: 7,
            keyexpr: WireexprView {
                body: WireexprViewVariant::WireexprLocal(WireexprLocalView {
                    id: 11,
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            ..Default::default()
        });
        moves(&mut observer, on_eleven, None);
        assert!(
            moves(&mut observer, undeclare(7), None),
            "a key declared under an id of our own space is bound to the key we declared"
        );
    }

    /// One plane takes a Declare, and reads of the peer what the record says beside its
    /// declaration: a queryable's lands among the peer's queryables and no subscriber of its id
    /// stands, its undeclaration takes it out, and the Interest it answers is learnt from it; the
    /// initial interest's Final ends the peer's first declarations, which it moves once, and another
    /// interest's moves nothing. The CONTROL is a subscriber of
    /// the same id, which the undeclared queryable leaves. Another peer learnt to answer Interests by
    /// a token's record moves what is watched once. Turned red by an entry that hands a queryable's
    /// record to the subscribers' plane, or a Final to the queryables', or a token's record answered
    /// before what it says of the peer is read.
    #[cfg(all(
        feature = "rx-control",
        feature = "declare-subscriber",
        feature = "declare-queryable"
    ))]
    #[test]
    fn a_declare_is_taken_by_one_plane_with_what_it_says_of_the_peer() {
        use wz_codecs::decl_final::DeclFinalView;
        use wz_codecs::decl_queryable::DeclQueryableView;
        use wz_codecs::decl_subscriber::DeclSubscriberView;
        use wz_codecs::declare::{DeclareView, DeclareViewVariant};
        use wz_codecs::undecl_queryable::UndeclQueryableView;
        use wz_codecs::wireexpr::{WireexprView, WireexprViewVariant};
        use wz_codecs::wireexpr_local::WireexprLocalView;
        let mut observer = crate::slot_observer::tests::observer_of_build::<LoggedTableSinks>();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        let key = || WireexprView {
            body: WireexprViewVariant::WireexprLocal(WireexprLocalView {
                id: 0,
                suffix_len: Some(7).into(),
                suffix: Some(sce_forge_runtime::codec::Text::try_from("topic/a").unwrap()).into(),
            }),
        };
        let mut take = |peers: &mut PeerTables, body, interest: Option<u64>| {
            let declare = DeclareView {
                body,
                interest_id: interest.into(),
                ..Default::default()
            };
            let record = crate::driver_loop::InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Declare(&declare),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            );
            observer.dispatch_declare_record(
                &mut HandleLog::default(),
                peers,
                &mut requesters,
                record.lent_declare().expect("a Declare"),
                &NoOtherPeers,
                TakenAhead::default(),
            )
        };
        let held = |peers: &PeerTables| {
            (
                peers.remote_subscribers().declared_count(),
                peers.remote_queryables().declared_count(),
            )
        };
        let queryable = DeclareViewVariant::CodecZenohDeclQueryable(DeclQueryableView {
            id: 4,
            keyexpr: key(),
            ..Default::default()
        });
        assert!(
            take(&mut peers, queryable, Some(5)),
            "the first record that tells the peer answers Interests, a queryable's as any"
        );
        assert_eq!(held(&peers), (0, 1), "a queryable and no subscriber");
        let subscriber = DeclareViewVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
            id: 4,
            keyexpr: key(),
            ..Default::default()
        });
        assert!(
            !take(&mut peers, subscriber, Some(5)),
            "known to answer them, and no filter stands"
        );
        assert_eq!(held(&peers), (1, 1), "one of each kind under one id");
        let gone = DeclareViewVariant::CodecZenohUndeclQueryable(UndeclQueryableView {
            id: 4,
            ..Default::default()
        });
        assert!(!take(&mut peers, gone, None));
        assert_eq!(held(&peers), (1, 0), "CONTROL: the subscriber stands");
        assert!(!peers.remote_subscribers().initial_declarations_final());
        let ended = DeclareViewVariant::CodecZenohDeclFinal(DeclFinalView::default());
        let initial = Some(crate::extbound::INITIAL_INTEREST_ID);
        assert!(
            !take(&mut peers, ended.clone(), Some(5)),
            "another interest's Final ends no first declarations"
        );
        assert!(!peers.remote_subscribers().initial_declarations_final());
        assert!(take(&mut peers, ended.clone(), initial));
        assert!(peers.remote_subscribers().initial_declarations_final());
        assert!(
            !take(&mut peers, ended, initial),
            "ended once, and a Final after it moves nothing"
        );
        #[cfg(feature = "liveliness-token")]
        {
            let mut other = PeerTables::new();
            let token = |id| {
                DeclareViewVariant::CodecZenohDeclToken(wz_codecs::decl_token::DeclTokenView {
                    id,
                    keyexpr: key(),
                    ..Default::default()
                })
            };
            assert!(
                take(&mut other, token(1), Some(5)),
                "a token's record as the first that tells it"
            );
            assert!(
                !take(&mut other, token(2), Some(5)),
                "and one after it tells nothing"
            );
            assert_eq!(held(&other), (0, 0), "a token is no row of either kind");
        }
    }

    /// The planes that tell a peer's declarations to observers leave a build whose sink types make
    /// no value, and stay in one whose do. Turned red by `NoSink` answering that it observes, or by
    /// a sink of values answering that it does not.
    #[test]
    fn only_a_sink_type_that_makes_values_observes() {
        use crate::decl_sink::{DeclSink, UndeclSink};
        assert_eq!(
            [
                <NoSink as DeclSink>::OBSERVES,
                <NoSink as UndeclSink>::OBSERVES,
                <crate::decl_sink::BoxedDeclSink as DeclSink>::OBSERVES,
                <crate::decl_sink::BoxedUndeclSink as UndeclSink>::OBSERVES,
            ],
            [false, false, true, true],
        );
    }

    /// A Declare's own entry, which a caller that matched the record's kind once hands it, still
    /// takes its subscribers' side: the alias a lent `DeclKexpr` binds there resolves a later Push
    /// the whole fan delivers, and the context is handed no sample of the record. Turned red by an
    /// entry that leaves the subscribers' side out (`SubscriberPeer::take_key_declare`),
    /// which leaves the later Push unresolved.
    #[cfg(feature = "rx-control")]
    #[test]
    fn a_declares_own_entry_binds_the_aliases_and_delivers_no_sample() {
        use crate::session_tables::KeyForm;
        use wz_codecs::lent::{Push, WireexprLocal};
        let mut observer = crate::slot_observer::tests::observer_of_build::<LoggedTableSinks>();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        let reached = observer
            .tables
            .declare_subscriber(
                "topic/a",
                Locality::Any,
                KeyForm::default(),
                BoxedSink::new(|_s: &SampleRef<'_>| {}),
            )
            .expect("a table of the build's bound has room");
        let declare = wz_codecs::lent::Declare {
            body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(
                wz_codecs::lent::DeclKexpr {
                    id: 7,
                    keyexpr: Wireexpr {
                        body: WireexprVariant::WireexprLocal(WireexprLocal {
                            id: 0,
                            suffix_len: Some(7).into(),
                            suffix: Some(
                                sce_forge_runtime::codec::Text::try_from("topic/a").unwrap(),
                            )
                            .into(),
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
        observer.dispatch_declare_record(
            &mut log,
            &mut peers,
            &mut requesters,
            record.lent_declare().expect("a Declare"),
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
                    suffix_len: Default::default(),
                    suffix: Default::default(),
                }),
            },
            ..Push::default()
        }
        .try_into_owned_in::<crate::wire::WireStorage>()
        .unwrap();
        let outcome = frame(vec![NetworkMessage::Push(Box::new(aliased))]);
        crate::driver_loop::deliver_frame(&outcome, |event| {
            observer.dispatch_event(
                &mut log,
                &mut peers,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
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
        const CALLED: bool = false;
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
        type Latch = crate::row_callback::NoCalls;
        type QueryablePresence = crate::session_tables::Present;
        type LivelinessPresence = crate::session_tables::Present;
        type FilterPresence = crate::session_tables::Present;
        type GetPresence = crate::session_tables::Present;
        type Told<K> = crate::session_tables::told::Untold<K>;
        type GetLegs = crate::get_legs::OwedLegs<1, 2>;
        type Published<Row> = crate::session_tables::Unpublished;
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
        type Latch = crate::row_callback::NoCalls;
        type QueryablePresence = crate::session_tables::Present;
        type LivelinessPresence = crate::session_tables::Present;
        type FilterPresence = crate::session_tables::Present;
        type GetPresence = crate::session_tables::Present;
        type Told<K> = crate::session_tables::told::Untold<K>;
        type GetLegs = crate::get_legs::OwedLegs<1, 2>;
        type Published<Row> = crate::session_tables::Unpublished;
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
            _sample: &SampleRef<'_>,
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
            _query: &crate::query_sink::QueryRef<'_>,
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

    /// Whether a build writes a query's `Final`: one that writes none ends no query on the wire.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    const WRITES_FINALS: bool = cfg!(feature = "codec-response-final");

    /// Whether the `Final` of the query of [`query_frame`] was written into `written`.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    fn final_written(written: &crate::declare_reply_sink::Recorder) -> bool {
        written
            .take()
            .iter()
            .any(|line| line.as_str() == "response-final 1")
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
        let mut observer = crate::slot_observer::tests::observer_of_build::<QuerySinks>();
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
        let written = crate::declare_reply_sink::Recorder::default();
        crate::driver_loop::deliver_frame(&query_frame(), |event| {
            observer.dispatch_event(
                &mut log,
                &mut peers,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &written,
            );
        });
        assert_eq!(log.0, vec![asked.handle]);
        assert_eq!(
            final_written(&written),
            WRITES_FINALS,
            "the routed query is written its Final"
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
            let mut observer = crate::slot_observer::tests::observer_of_build::<QuerySinks>();
            let mut peers = PeerTables::new();
            let mut requesters = Req::new();
            let asked = observer
                .tables
                .declare_queryable("q/a", Locality::Any, false, KeyForm::default(), AskedRow)
                .expect("a table of the build's bound has room");
            let mut log = QueryLog::default();
            let written = crate::declare_reply_sink::Recorder::default();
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
                    &crate::declare_reply_sink::Unanswered,
                    &written,
                )
            });
            if taken {
                assert!(
                    log.0.is_empty(),
                    "a query the caller took is asked of no row"
                );
                assert!(!final_written(&written), "its Final is the caller's to owe");
            } else {
                assert_eq!(
                    log.0,
                    vec![asked.handle],
                    "a query no caller took is dispatched"
                );
                assert_eq!(
                    final_written(&written),
                    WRITES_FINALS,
                    "the routed query is written its Final"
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
            let mut observer = crate::slot_observer::tests::observer_of_build::<QuerySinks>();
            let mut peers = PeerTables::new();
            let mut requesters = Req::new();
            let asked = observer
                .tables
                .declare_queryable("q/a", Locality::Any, false, KeyForm::default(), AskedRow)
                .expect("a table of the build's bound has room");
            let mut log = QueryLog::default();
            let written = crate::declare_reply_sink::Recorder::default();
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
                    &crate::declare_reply_sink::Unanswered,
                    &written,
                );
            });
            if taken {
                assert!(
                    log.0.is_empty(),
                    "a query the caller took is asked of no row"
                );
                assert!(!final_written(&written), "its Final is the caller's to owe");
            } else {
                assert_eq!(
                    log.0,
                    vec![asked.handle],
                    "CONTROL: the query is dispatched"
                );
                assert_eq!(
                    final_written(&written),
                    WRITES_FINALS,
                    "CONTROL: its Final is written"
                );
            }
        }
    }

    /// A row that holds no queryable is asked nothing, whatever context the sink set names: the
    /// query still reaches it and is owed its Final, and the context records no row.
    #[cfg(all(feature = "query-queryable", feature = "alloc"))]
    #[test]
    fn a_row_of_no_queryable_is_asked_nothing_whatever_the_context() {
        use crate::session_tables::KeyForm;
        let mut observer = crate::slot_observer::tests::observer_of_build::<UnitSinks>();
        let mut peers = PeerTables::new();
        let mut requesters = Req::new();
        observer
            .tables
            .declare_queryable("q/a", Locality::Any, false, KeyForm::default(), ())
            .expect("a table of the build's bound has room");
        let mut log = QueryLog::default();
        let written = crate::declare_reply_sink::Recorder::default();
        crate::driver_loop::deliver_frame(&query_frame(), |event| {
            observer.dispatch_event(
                &mut log,
                &mut peers,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &written,
            );
        });
        assert!(log.0.is_empty(), "no row of no queryable is recorded");
        assert_eq!(
            final_written(&written),
            WRITES_FINALS,
            "the routed query is written its Final"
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
        type Latch = crate::row_callback::NoCalls;
        type QueryablePresence = crate::session_tables::Present;
        type LivelinessPresence = crate::session_tables::Present;
        type FilterPresence = crate::session_tables::Present;
        type GetPresence = crate::session_tables::Present;
        type Told<K> = crate::session_tables::told::Untold<K>;
        type GetLegs = crate::get_legs::OwedLegs<1, 2>;
        type Published<Row> = crate::session_tables::Unpublished;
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
            _sample: &SampleRef<'_>,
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
            _query: &crate::query_sink::QueryRef<'_>,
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
        let mut observer = crate::slot_observer::tests::observer_of_build::<TokenSinks>();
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
            observer.dispatch_event(
                &mut log,
                &mut peers,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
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
        let mut observer = crate::slot_observer::tests::observer_of_build::<TokenSinks>();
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
            observer.dispatch_event(
                &mut log,
                &mut first,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
        });
        crate::driver_loop::deliver_frame(&token(5, "t/b"), |event| {
            observer.dispatch_event(
                &mut log,
                &mut second,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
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
        let mut observer = crate::slot_observer::tests::observer_of_build::<TokenSinks>();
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
            observer.dispatch_event(
                &mut log,
                &mut first,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
        });
        crate::driver_loop::deliver_frame(&token(9), |event| {
            observer.dispatch_event(
                &mut log,
                &mut second,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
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
        let mut observer = crate::slot_observer::tests::observer_of_build::<TokenSinks>();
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
                observer.dispatch_event(
                    &mut log,
                    &mut *peers,
                    &mut requesters,
                    event,
                    &crate::declare_reply_sink::Unanswered,
                    &crate::declare_reply_sink::Unanswered,
                );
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
        let mut observer = crate::slot_observer::tests::observer_of_build::<TokenSinks>();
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
            observer.dispatch_event(
                &mut log,
                &mut first,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
        });
        crate::driver_loop::deliver_frame(&token(9), |event| {
            observer.dispatch_event(
                &mut log,
                &mut second,
                &mut requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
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
        let mut observer = crate::slot_observer::tests::observer_of_build::<TokenSinks>();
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
                observer.dispatch_event(
                    &mut log,
                    &mut *peers,
                    &mut requesters,
                    event,
                    &crate::declare_reply_sink::Unanswered,
                    &crate::declare_reply_sink::Unanswered,
                );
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
        let mut subscribers = subscribers.expect("the session tables keep liveliness subscribers");
        assert_eq!(
            presence.replay_to(&mut subscribers, &mut log, u64::from(asked.id)),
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
    /// nothing: the token is neither told to a row nor bound in the peer's table. The CONTROL is
    /// the same frame with nothing taken, which tells the token and binds it. Turned red by a
    /// plane that takes a token its caller took.
    #[cfg(all(feature = "liveliness-subscriber", feature = "alloc"))]
    #[test]
    fn a_caller_that_took_the_tokens_leaves_the_plane_none_of_them() {
        use crate::declare::liveliness_sample::LivelinessSampleKind;
        use crate::session_tables::KeyForm;
        for taken in [false, true] {
            let mut observer = crate::slot_observer::tests::observer_of_build::<TokenSinks>();
            let mut peers = PeerTables::new();
            let mut requesters = Req::new();
            let asked = observer
                .tables
                .declare_liveliness_subscriber("t/a", true, KeyForm::default(), AskedRow)
                .expect("a table of the build's bound has room");
            let outcome = frame(vec![NetworkMessage::Declare(Box::new(
                fx::declare_envelope_decl_token(fx::decl_token(5, 0, Some("t/a"))),
            ))]);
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
                    &crate::declare_reply_sink::Unanswered,
                    &crate::declare_reply_sink::Unanswered,
                );
            });
            if taken {
                assert!(
                    log.0.is_empty(),
                    "a token the caller took is told to no row"
                );
                assert_eq!(peers.tokens().count(), 0, "nor bound by the plane");
            } else {
                assert_eq!(
                    log.0,
                    vec![(asked.handle, LivelinessSampleKind::Put)],
                    "CONTROL: the token is told"
                );
                assert_eq!(peers.tokens().count(), 1, "CONTROL: and bound");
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
            f.observer.dispatch_event(
                &mut (),
                &mut f.peers,
                &mut f.requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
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

    /// A Declare lent where its frame lies is one message already: the planes tell it whatever the
    /// caller says it took of a frame's Declares (`TakenAhead::declares`), and a caller's dispatch
    /// of the owned `Declare` message (`Self::dispatch_declare_message`) tells it as the record's
    /// pass does. Turned red by a record pass that skips a lent Declare its caller named taken, or
    /// a message dispatch that tells nothing.
    #[cfg(feature = "declare-subscriber")]
    #[test]
    fn a_caller_that_takes_the_declares_tells_each_once_by_its_message() {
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
                    &crate::declare_reply_sink::Unanswered,
                    &crate::declare_reply_sink::Unanswered,
                )
            });
            assert_eq!(
                *f.declared.lock().unwrap(),
                vec!["ours/x".to_string()],
                "the frame's pass"
            );
        }
        let mut f = fixture(true);
        let declare = NetworkMessage::Declare(Box::new(fx::declare_envelope_decl_subscriber(
            fx::decl_subscriber_nonlocal(1, 7, None),
        )));
        f.observer
            .dispatch_declare_message(&mut f.peers, &f.requesters, &declare, &NoOtherPeers);
        assert_eq!(
            *f.declared.lock().unwrap(),
            vec!["ours/x".to_string()],
            "the message's dispatch tells it once"
        );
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
            f.observer.dispatch_event(
                &mut (),
                &mut f.peers,
                &mut f.requesters,
                event,
                &crate::declare_reply_sink::Unanswered,
                &crate::declare_reply_sink::Unanswered,
            );
        });
        assert!(
            f.ours.lock().unwrap().is_empty() && f.theirs.lock().unwrap().is_empty(),
            "an M=0 alias must refuse with no own space, never fall back to the peer's table"
        );
        assert!(f.declared.lock().unwrap().is_empty());
    }

    /// A sink that counts the bursts a drain opens, the `Final`s of queries and the `Final`s of
    /// Interests it is handed, and the answer windows opened (the outermost of nested ones), and
    /// sends nothing.
    #[cfg(feature = "interest-answer")]
    #[derive(Default)]
    struct Bursts {
        bursts: core::cell::Cell<usize>,
        query_finals: core::cell::Cell<usize>,
        interest_finals: core::cell::Cell<usize>,
        windows: core::cell::Cell<usize>,
        open: core::cell::Cell<bool>,
    }

    #[cfg(feature = "interest-answer")]
    impl ResponseSink for Bursts {
        #[cfg(all(feature = "codec-response", feature = "storage-profile"))]
        fn send_reply_parts(&self, _parts: &crate::reply_stage::ReplyParts<'_>) {}

        #[cfg(feature = "codec-response-final")]
        fn send_response_final(
            &self,
            _request_id: crate::wire_id::RequestId,
            _qos: crate::sample::QosLevel,
        ) {
            self.query_finals.set(self.query_finals.get() + 1);
        }

        fn begin_burst(&self) -> bool {
            self.bursts.set(self.bursts.get() + 1);
            true
        }
    }

    #[cfg(feature = "interest-answer")]
    impl DeclareReplySink for Bursts {
        #[cfg(feature = "liveliness-token")]
        fn send_declare_token_reply(
            &self,
            _token_id: u64,
            _keyexpr: &str,
            _interest_id: u64,
        ) -> crate::response_sink::ReplySent {
            Ok(())
        }

        fn send_declare_final_reply(&self, _interest_id: u64) -> crate::response_sink::ReplySent {
            self.interest_finals.set(self.interest_finals.get() + 1);
            Ok(())
        }

        fn send_declare_subscriber_reply(
            &self,
            _subscriber_id: u64,
            _keyexpr: &str,
            _interest_id: u64,
        ) -> crate::response_sink::ReplySent {
            Ok(())
        }

        #[cfg(feature = "declare-undeclare")]
        fn send_undeclare_subscriber_reply(
            &self,
            _subscriber_id: u64,
        ) -> crate::response_sink::ReplySent {
            Ok(())
        }

        fn begin_answer(&self) -> bool {
            if self.open.replace(true) {
                return false;
            }
            self.windows.set(self.windows.get() + 1);
            true
        }

        fn end_answer(&self, opened: bool) {
            if opened {
                self.open.set(false);
            }
        }
    }

    #[cfg(feature = "interest-answer")]
    impl LivelinessGetPrune for Bursts {
        #[cfg(feature = "liveliness-get")]
        fn prune_liveliness_get_interest(&self, _interest_id: u64) {}
    }

    /// The peer's CURRENT subscribers Interest `9` on `ours/x`, which the fixture's own
    /// subscription answers, dispatched through `f` and answered into `answers`, which any query
    /// would be answered into as well.
    #[cfg(feature = "interest-answer")]
    fn ask_ours(f: &mut Fixture, answers: &Bursts) {
        let interest = crate::interest_build::build_interest_kinds_with_aggregate(
            9,
            crate::interest_build::InterestKinds::SUBSCRIBERS,
            true,
            false,
            false,
            0,
            Some("ours/x"),
        )
        .expect("a literal key builds");
        let outcome = frame(vec![NetworkMessage::Interest(interest)]);
        crate::driver_loop::deliver_frame(&outcome, |event| {
            f.observer.dispatch_event(
                &mut (),
                &mut f.peers,
                &mut f.requesters,
                event,
                answers,
                answers,
            );
        });
    }

    /// A dispatch that answers no query opens no burst, whose close takes the lock of every conduit
    /// to send what it gathered: an Interest answered as it is read is written in the answer's own
    /// window, and no burst. Turned red by a burst opened for an event that carries no query, or by
    /// a chain written outside a window.
    #[cfg(feature = "interest-answer")]
    #[test]
    fn a_dispatch_that_answers_no_query_opens_no_burst() {
        let mut f = fixture(false);
        let bursts = Bursts::default();
        ask_ours(&mut f, &bursts);
        assert_eq!(
            (bursts.windows.get(), bursts.interest_finals.get()),
            (1, 1),
            "the Interest's chain, ended by its Final, written in one window as it was read"
        );
        assert_eq!(bursts.bursts.get(), 0, "and no burst was opened");
        assert_eq!(
            bursts.query_finals.get(),
            0,
            "nor any query's Final written"
        );
    }
}

#[cfg(all(test, feature = "alloc"))]
mod placed_tests {
    //! An observer whose application tables a region places, and a face's requesters lent their
    //! rows by their description, and an observer over the registries of the build's profile held to the
    //! session's limits: what bounds each table, where their keys lie, and that the tables answer
    //! a peer side of another policy.
    use super::*;
    use crate::bounded::{seq_bytes, Arena, Lent, Region, TableLender, ARENA_ALIGN};
    use crate::key_arena::{KeyArena, KeySpace};
    use crate::limit_binding::LimitSpec;
    use crate::limits::SessionLimits;
    use crate::locality::Locality;
    use crate::registry_error::RegisterError;
    use crate::reply::ReplyHandle;
    use crate::reply_acceptance::ReplyAcceptance;
    use crate::reply_sink::{BoxedReplySink, ReplyRef};
    use crate::session_tables::tests::{placed, PLACED_KEY_BYTES};
    use crate::session_tables::KeyForm;
    use crate::sink::{BoxedSink, SampleRef};
    use crate::wire_id::RequestId;
    use core::ptr::NonNull;

    fn sink() -> BoxedSink {
        BoxedSink::new(|_sample: &SampleRef<'_>| {})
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
        type Latch = crate::row_callback::NoCalls;
        type QueryablePresence = crate::session_tables::Present;
        type LivelinessPresence = crate::session_tables::Present;
        type FilterPresence = crate::session_tables::Present;
        type GetPresence = crate::session_tables::Present;
        type Told<K> = crate::session_tables::told::Untold<K>;
        type GetLegs = crate::get_legs::OwedLegs<1, 2>;
        type Published<Row> = crate::session_tables::Unpublished;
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

    /// An observer of table-set subscriptions over tables of the region policy held to `rows`,
    /// their keys kept in at most `key_bytes` of the region's key arena, with that arena's space;
    /// its watchers' lists are placed no rows.
    fn observer_in(
        rows: &TableRows,
        key_bytes: usize,
    ) -> (SlotObserverOf<TableSinks, Region>, KeySpace) {
        let (tables, keys) = placed::<BoxedRows>(rows, key_bytes);
        let mut observer = SlotObserverOf {
            room: Default::default(),
            tables,
            #[cfg(feature = "switchboard")]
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
        };
        observer.limit_to(&SessionLimits::defaults());
        (observer, keys)
    }

    /// [`observer_in`] of `subscribers` rows of the table set.
    fn observer_with(subscribers: usize) -> SlotObserverOf<TableSinks, Region> {
        let rows = TableRows {
            subscribers,
            ..TableRows::default()
        };
        observer_in(&rows, PLACED_KEY_BYTES).0
    }

    /// A table set holding the observer's subscriptions holds the rows its `TableRows` state:
    /// held to one row, the second subscription is refused as a full table, and a set held to none
    /// refuses the first.
    #[test]
    fn a_placed_table_set_keeps_the_subscriptions_its_rows_hold() {
        let mut observer = observer_with(1);
        observer
            .tables
            .declare_subscriber("demo/a", Locality::Any, KeyForm::default(), sink())
            .expect("the one row is free");
        let refused = observer
            .tables
            .declare_subscriber("demo/b", Locality::Any, KeyForm::default(), sink())
            .expect_err("one row is held");
        assert!(matches!(refused.why, RegisterError::TableFull));
        assert!(observer.tables.has_local_matching("demo/a"));
        assert!(!observer.tables.has_local_matching("demo/b"));

        let mut none = observer_with(0);
        let refused = none
            .tables
            .declare_subscriber("demo/a", Locality::Any, KeyForm::default(), sink())
            .expect_err("no row is held");
        assert!(matches!(refused.why, RegisterError::TableFull));
    }

    /// An observer of the region policy lent its rows by one walk of its description
    /// ([`SlotObserverOf::places`]) hands each watcher pair its own rows among them: each table's
    /// observer lies in its own pair's rows, read through the rows' pointer, and the observer's
    /// drop takes each out. Turned red by a description that lends one pair another's rows, or
    /// lends a pair none, whose install is refused.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "liveliness-token",
        not(feature = "switchboard")
    ))]
    #[test]
    fn a_region_observer_lends_each_watcher_pair_rows_of_its_own() {
        use core::ptr::addr_of_mut;

        /// A watcher of declarations and undeclarations that does nothing.
        struct Watch;

        impl DeclSink for Watch {
            type Own = ();

            fn on_declared(&mut self, _decl: &dyn crate::decl_sink::DeclView) {}
        }

        impl UndeclSink for Watch {
            fn on_undeclared(&mut self, _id: u64) {}
        }

        /// [`TableSinks`] whose watchers are [`Watch`]es.
        struct WatchSinks;

        impl ObserverSinks for WatchSinks {
            type Subscriber = BoxedSink;
            type SubscriberId = crate::session_tables::SubscriberHandle;
            type QueryableId = crate::session_tables::QueryableHandle;
            type LivelinessSubscriberId = crate::session_tables::LivelinessSubscriberHandle;
            type Delivery = ();
            type Tables<P: Storage> = SessionTables<BoxedRows, P>;
            type Queryable = NoSink;
            type LivelinessSubscriber = NoSink;
            type Declared = Watch;
            type Undeclared = Watch;
        }

        /// An observer, its rows laid out apart by its description, as a region lays them out.
        #[repr(C)]
        struct Observed {
            observer: SlotObserverOf<WatchSinks, Region>,
        }
        fn zero_empty<T: crate::bounded::ZeroEmpty>() {}
        zero_empty::<SlotObserverOf<WatchSinks, Region>>();

        let layout = std::alloc::Layout::new::<Observed>();
        // SAFETY: the layout is of a type of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<Observed>();
        let at = NonNull::new(block).expect("the test allocator answers");
        let lines =
            SlotObserverOf::<WatchSinks, Region>::places(core::mem::offset_of!(Observed, observer));
        // SAFETY: the block is this test's alone and its observer is empty at zero bytes
        // (`ZeroEmpty`, asserted above); the rows go back after the observer is dropped below.
        let rows = unsafe { crate::bounded::TestRows::lend(at.cast::<u8>(), lines.seq_lines()) };
        // SAFETY: as above; the reference is to the observer alone, never to its rows.
        let observer = unsafe { &mut *addr_of_mut!((*at.as_ptr()).observer) };
        observer.limit_to(&SessionLimits::BUILD);
        // Each table's declaration observer takes the id its pair's count has reached: an
        // undeclaration observer taken out before it moves the count by one.
        let subscribers = observer
            .remote_subscribers
            .on_subscriber_declared_sink(Watch)
            .expect("within the rows");
        let id = observer
            .remote_queryables
            .on_queryable_undeclared_sink(Watch)
            .expect("within the rows");
        assert!(observer
            .remote_queryables
            .remove_queryable_undeclared_sink(id));
        let queryables = observer
            .remote_queryables
            .on_queryable_declared_sink(Watch)
            .expect("within the rows");
        for _ in 0..2 {
            let id = observer
                .liveliness
                .on_token_undeclared_sink(Watch)
                .expect("within the rows");
            assert!(observer.liveliness.remove_token_undeclared_sink(id));
        }
        let tokens = observer
            .liveliness
            .on_token_declared_sink(Watch)
            .expect("within the rows");
        assert_eq!((subscribers, queryables, tokens), (0, 1, 2));
        // Each pair's lines are its handle, its declaration observers' and its undeclaration
        // observers', in the order the description names the pairs.
        let lines = lines.seq_lines();
        assert_eq!(lines.len(), 3 * crate::decl_sink::DECL_OBSERVER_LINES);
        // SAFETY: the first declaration observer's row of each pair holds its observer, read
        // through the rows' pointer while nothing changes it; each span the walk wrote is read
        // through the block's.
        let held = [1, 4, 7].map(|line| unsafe {
            (*rows
                .column(at.cast::<u8>(), &lines[line])
                .as_ptr()
                .cast::<crate::decl_sink::KeyedSink<Watch>>())
            .id
        });
        assert_eq!(held, [0, 1, 2], "each pair's observer lies in its own rows");
        // SAFETY: the observer is dropped once, in place, taking its observers out of its rows;
        // then the block goes back with its layout, and the rows after it.
        unsafe {
            core::ptr::drop_in_place(addr_of_mut!((*at.as_ptr()).observer));
            std::alloc::dealloc(block.cast::<u8>(), layout);
        }
        drop(rows);
    }

    /// The own zid a peer's tables hold is inline whatever their policy: a side of the lent policy,
    /// lent no rows at all, keeps it.
    #[test]
    fn a_lent_peer_side_keeps_its_own_zid() {
        let mut side = crate::pubsub::SubscriberPeer::<crate::bounded::Lent>::default();
        assert!(side.set_own_zid_bytes(&[1, 2, 3]));
        assert_eq!(side.own_zid(), Some(&[1u8, 2, 3][..]));
    }

    /// The application's tables answer the tables of a peer of any storage policy: an observer of
    /// the region policy dispatches against a peer of the static policy, and a lost link drops
    /// what that peer declared, which is nothing here.
    #[test]
    fn a_placed_observer_dispatches_against_a_peer_of_the_static_policy() {
        let mut observer = observer_with(2);
        let mut peers = PeerTables::<crate::bounded::Static>::new_static();
        let mut requesters = Requesters::<BoxedReplySink, BoxedReplySink>::new();
        observer.dispatch_event(
            &mut (),
            &mut peers,
            &mut requesters,
            IterationEvent::AppWake,
            &crate::declare_reply_sink::Unanswered,
            &crate::declare_reply_sink::Unanswered,
        );
        assert_eq!(observer.flush_declarations_on_link_loss(&mut peers), 0);
    }

    /// The peers of a session's faces compose every key their Declares name in the session's one
    /// room, an alias's and a subscriber's alike, each over what the last one left there, and each
    /// row keeps its own. A key past the room is refused and counted, the rows as they were. Turned
    /// red by a table that composes in a room of its own, which leaves the session's as it was, or
    /// by a key composed after the last one.
    #[cfg(all(
        wz_lent_records,
        feature = "codec-declare",
        feature = "declare-subscriber",
        feature = "rx-control"
    ))]
    #[test]
    fn a_sessions_peers_compose_the_keys_they_declare_in_its_one_room() {
        use crate::wireexpr_resolve::ComposeRoom;
        use alloc::string::{String, ToString};
        use alloc::vec::Vec;
        use wz_codecs::lent::{
            DeclKexpr, DeclSubscriber, Declare, DeclareVariant, Wireexpr, WireexprLocal,
            WireexprVariant,
        };
        type Peers = PeerTables<crate::bounded::Static>;

        /// The key the sender's id `base` names with `suffix` after it, or `suffix` whole.
        fn key(base: u16, suffix: &str) -> Wireexpr<'_> {
            Wireexpr {
                body: WireexprVariant::WireexprLocal(WireexprLocal {
                    id: base,
                    suffix_len: Some(suffix.len() as u64).into(),
                    suffix: Some(
                        sce_forge_runtime::codec::Text::try_from(suffix).expect("a key's text"),
                    )
                    .into(),
                }),
            }
        }
        let alias = |id, keyexpr| {
            DeclareVariant::CodecZenohDeclKexpr(DeclKexpr {
                id,
                keyexpr,
                ..Default::default()
            })
        };
        let subscriber = |id, keyexpr| {
            DeclareVariant::CodecZenohDeclSubscriber(DeclSubscriber {
                id,
                keyexpr,
                ..Default::default()
            })
        };
        let mut observer = observer_with(0);
        let mut requesters = Requesters::<BoxedReplySink, BoxedReplySink>::new();
        // The record read, and what the room holds after it.
        let mut take = |peers: &mut Peers, body: DeclareVariant<'_>| -> String {
            let wire = Declare {
                body,
                ..Default::default()
            }
            .encode_to_vec();
            let declare = wz_codecs::declare::DeclareView::decode(
                &mut sce_forge_runtime::codec::SceCursor::new(&wire),
            )
            .expect("it decodes");
            let record = crate::driver_loop::InPlaceRecord::of_frame(
                crate::driver_loop::RecordView::Declare(&declare),
                true,
                0,
                crate::qos::Priority::DEFAULT,
            );
            observer.dispatch_declare_record(
                &mut (),
                peers,
                &mut requesters,
                record.lent_declare().expect("a Declare"),
                &NoOtherPeers,
                TakenAhead::default(),
            );
            observer
                .room
                .buffer(&mut Default::default())
                .as_str()
                .to_string()
        };
        let (mut one, mut other) = (Peers::new_static(), Peers::new_static());
        assert_eq!(
            take(&mut one, alias(3, key(0, "one/longer/base"))),
            "",
            "CONTROL: a whole key is read where its frame lies"
        );
        take(&mut other, alias(3, key(0, "other")));
        assert_eq!(take(&mut one, alias(4, key(3, "/x"))), "one/longer/base/x");
        assert_eq!(take(&mut other, alias(4, key(3, "/y"))), "other/y");
        assert_eq!(
            take(&mut one, subscriber(1, key(4, "/s"))),
            "one/longer/base/x/s"
        );
        assert_eq!(take(&mut other, subscriber(1, key(4, "/s"))), "other/y/s");

        let long = "a".repeat(crate::caps::MAX_KEYEXPR_BYTES);
        take(&mut other, alias(5, key(0, &long)));
        take(&mut other, subscriber(2, key(5, "/s")));
        assert_eq!(
            other.remote_subscribers().refusals(),
            1,
            "a key past the room is refused and counted"
        );
        for (peers, held) in [(&one, "one/longer/base/x/s"), (&other, "other/y/s")] {
            let rows: Vec<(u64, &str)> = peers.remote_subscribers().iter_declared().collect();
            assert_eq!(rows, [(1, held)]);
        }
    }

    /// Two subscriptions admitted by the session's limits: the third is refused as a full table,
    /// and the room an unregistration gives back takes the next. Turned red by registries that
    /// read their bound from the build rather than from the limits they are held to.
    #[test]
    fn an_observer_refuses_past_the_subscriptions_its_limits_admit() {
        let mut limits = SessionLimits::defaults();
        if let Err(refused) = limits.select_max_subscriptions(Quota::at_most(2)) {
            // Only a build that keeps another value alone refuses two, and its refusal is what
            // it has to show; a build that allows a choice fails here.
            assert!(
                crate::limits::MaxSubscriptions::DOMAIN.is_singleton(),
                "two refused where the build allows a choice: {refused}"
            );
            return;
        }
        let mut observer = SlotObserverOf::<HeapSinks>::with_limits(&limits);
        let first = observer
            .tables
            .subscribers
            .register_sink("demo/a", Locality::Any, sink())
            .expect("under the limit");
        observer
            .tables
            .subscribers
            .register_sink("demo/b", Locality::Any, sink())
            .expect("at the limit");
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

    /// A wild key is canonized in a working buffer of its own, not one of the table's placed
    /// policy, so the placed tables take it as any other key.
    #[test]
    fn a_placed_observer_takes_a_wild_key() {
        let mut observer = observer_with(1);
        assert!(observer
            .tables
            .declare_subscriber("demo/**", Locality::Any, KeyForm::default(), sink())
            .is_ok());
    }

    /// The registries of an observer are each held to their own limit: one queryable admitted,
    /// the second is refused as a full table, and the subscriber table's room is its own.
    #[cfg(feature = "query-queryable")]
    #[test]
    fn an_observers_registries_are_each_held_to_their_own_limit() {
        use crate::query_sink::{BoxedQuerySink, QueryRef, ReplyOut};
        let answer = || BoxedQuerySink::new(|_q: &QueryRef<'_>, _r: &mut dyn ReplyOut| {});
        let mut limits = SessionLimits::defaults();
        if let Err(refused) = limits.select_max_queryables(Quota::at_most(1)) {
            // Only a build that keeps another value alone refuses one, and its refusal is what
            // it has to show; a build that allows a choice fails here.
            assert!(
                crate::limits::MaxQueryables::DOMAIN.is_singleton(),
                "one refused where the build allows a choice: {refused}"
            );
            return;
        }
        let mut observer = SlotObserverOf::<HeapSinks>::with_limits(&limits);
        observer
            .tables
            .queryables
            .register_sink("q/a", Locality::Any, false, answer())
            .expect("the one queryable is admitted");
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
            .expect("the subscriber table's room is its own");
    }

    /// The session's own tokens are a registry of the application's tables, held to its own
    /// limit: one token admitted, the second is refused as a full table, and the tables answer a
    /// peer's Interest from that registry. Turned red by tables that keep no registry of the
    /// tokens, by one held to another limit, or by tables that answer from another holder.
    #[cfg(feature = "liveliness-token")]
    #[test]
    fn an_observers_tokens_are_a_registry_of_its_tables_held_to_their_own_limit() {
        let mut limits = SessionLimits::defaults();
        if let Err(refused) = limits.select_max_local_tokens(Quota::at_most(1)) {
            // Only a build that keeps another value alone refuses one, and its refusal is what
            // it has to show; a build that allows a choice fails here.
            assert!(
                crate::limits::MaxLocalTokens::DOMAIN.is_singleton(),
                "one refused where the build allows a choice: {refused}"
            );
            return;
        }
        let mut observer = SlotObserverOf::<HeapSinks>::with_limits(&limits);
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

    /// The requesters of one face, with the heap profile's reply sinks, of the lent policy: a
    /// region's own requesters hold no rows, so their description lends a lent table's.
    type Placing = Requesters<BoxedReplySink, BoxedReplySink, Lent>;

    /// A face's requesters and their key arena, in a block of their own.
    struct PlacedRequesters {
        requesters: Placing,
        keys: KeyArena<PLACED_KEY_BYTES>,
    }

    /// Requesters of the lent policy in a zeroed block the test process leaks, lent their rows at
    /// the build's bounds by their description from an arena it leaks too, held to `limits`, the
    /// keys their gets are gated on kept in at most `key_bytes` of the block's key arena, with
    /// that arena's space.
    fn requesters_in(limits: &SessionLimits, key_bytes: usize) -> (Placing, KeySpace) {
        let layout = std::alloc::Layout::new::<PlacedRequesters>();
        // SAFETY: the layout is of a type of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) };
        let region = NonNull::new(block).expect("the test allocator answers");
        let at = block.cast::<PlacedRequesters>();
        // SAFETY: the block is a `PlacedRequesters` whose key arena is `ZeroEmpty`; the
        // requesters are written as `Default` makes them before they are lent, as their
        // description asks. The block is leaked, so the key arena neither moves nor is given back,
        // and it is reached by this one reference, made before any key exists and not used after
        // `space`.
        let space = unsafe {
            core::ptr::addr_of_mut!((*at).requesters).write(Placing::default());
            (*core::ptr::addr_of_mut!((*at).keys))
                .space_of(key_bytes, limits.max_keyexpr_bytes_held())
        };
        let lines = Placing::places(core::mem::offset_of!(PlacedRequesters, requesters));
        let counts = RequesterRows {
            queries: caps::MAX_PENDING_QUERIES,
            liveliness_gets: caps::MAX_PENDING_LIVELINESS_GETS,
        }
        .counts();
        let bytes = seq_bytes(lines.seq_lines(), &counts).expect("within the address space");
        let memory_layout =
            std::alloc::Layout::from_size_align(bytes.max(1), ARENA_ALIGN).expect("a layout");
        // SAFETY: the layout is of some bytes.
        let memory = NonNull::new(unsafe { std::alloc::alloc_zeroed(memory_layout) })
            .expect("the test allocator answers");
        // SAFETY: the memory is aligned to `ARENA_ALIGN`, holds `bytes`, and is leaked, so it
        // outlives every table the arena lends.
        let mut arena = unsafe { Arena::over(memory, bytes) };
        let mut lend = TableLender::new(&mut arena);
        // SAFETY: the description is the block's own, its lines naming the registries' columns
        // and handle in it, which nothing else reaches; the key arena stays in the leaked block.
        unsafe { crate::key_arena::lend_region(region, space, &lines, &counts, &mut lend) };
        lend.finish().expect("the arena holds every table's rows");
        // SAFETY: the requesters' rows and keys lie outside them, in the arena's memory and the
        // block's key arena, so the requesters moved out reach them where they were lent; the
        // block's copy is never read or dropped again.
        let mut requesters = unsafe { core::ptr::read(core::ptr::addr_of!((*at).requesters)) };
        requesters.limit_to(limits);
        (requesters, space)
    }

    fn reply_sink() -> BoxedReplySink {
        BoxedReplySink::new(|_reply: &ReplyRef<'_>| {}, |_rid: RequestId| {})
    }

    /// Hold query `rid` pending in `requesters`, accepting a reply on any key.
    fn hold(requesters: &mut Placing, rid: RequestId) -> Result<ReplyHandle, RegisterError> {
        requesters
            .replies
            .register_sink(rid, 1, None, ReplyAcceptance::Any, reply_sink())
    }

    /// Two pending queries admitted: the third get finds no room and is refused as a full table,
    /// and the room its end gives back holds the next.
    #[test]
    fn placed_requesters_refuse_a_get_past_their_limit() {
        let mut limits = SessionLimits::defaults();
        if let Err(refused) = limits.select_max_pending_queries(Quota::at_most(2)) {
            // Only a build that keeps another value alone refuses two, and its refusal is what
            // it has to show; a build that allows a choice fails here.
            assert!(
                crate::limits::MaxPendingQueries::DOMAIN.is_singleton(),
                "two refused where the build allows a choice: {refused}"
            );
            return;
        }
        let (mut requesters, _) = requesters_in(&limits, PLACED_KEY_BYTES);
        assert!(requesters.replies.has_room());
        hold(&mut requesters, 1).expect("a row is free");
        hold(&mut requesters, 2).expect("the last one admitted");
        assert!(!requesters.replies.has_room(), "both admitted are held");
        assert!(matches!(
            hold(&mut requesters, 3),
            Err(RegisterError::TableFull)
        ));
        assert_eq!(requesters.replies.len(), 2, "the refusal held nothing");
        assert!(requesters.replies.unregister(1));
        assert!(requesters.replies.has_room());
        hold(&mut requesters, 3).expect("the room given back holds the next");
    }

    /// The patterns of a placed observer's subscriptions lie in the key arena it was handed, a
    /// block each as long as the pattern, and match as they did inline: a subscription on
    /// `demo/a/x` matches `demo/a/x` and not `demo/b`. Its undeclaration gives the block back, and
    /// the next pattern of that length takes the same bytes.
    #[test]
    fn a_placed_observers_patterns_lie_in_the_key_arena_and_match_as_before() {
        use crate::key_arena::block_bytes;

        let rows = TableRows {
            subscribers: 2,
            ..TableRows::default()
        };
        let (mut observer, keys) = observer_in(&rows, 256);
        let sub = observer
            .tables
            .declare_subscriber("demo/a/x", Locality::Any, KeyForm::default(), sink())
            .expect("a row and a block are free");
        assert!(observer.tables.has_local_matching("demo/a/x"));
        assert!(!observer.tables.has_local_matching("demo/b"));
        assert_eq!(
            keys.counts().used,
            block_bytes("demo/a/x".len()).expect("short"),
            "one block of the pattern's length"
        );
        let peak = keys.counts().peak;
        assert!(observer.tables.undeclare_subscriber(sub.handle).is_some());
        assert_eq!(keys.counts().used, 0, "the block went back");
        observer
            .tables
            .declare_subscriber("demo/c/y", Locality::Any, KeyForm::default(), sink())
            .expect("the block given back holds the next");
        assert!(observer.tables.has_local_matching("demo/c/y"));
        assert_eq!(keys.counts().peak, peak, "the same bytes, taken again");
    }

    /// A subscription whose pattern finds no room in the observer's key arena is refused as a
    /// full table refuses it, with a row still free, and counted by the arena; the block an
    /// undeclaration gives back takes it.
    #[test]
    fn a_placed_observer_refuses_a_pattern_its_key_arena_cannot_hold() {
        use crate::key_arena::block_bytes;

        let rows = TableRows {
            subscribers: 2,
            ..TableRows::default()
        };
        let (mut observer, keys) =
            observer_in(&rows, block_bytes("demo/k/1".len()).expect("short"));
        let first = observer
            .tables
            .declare_subscriber("demo/k/1", Locality::Any, KeyForm::default(), sink())
            .expect("room for one pattern");
        let refused = observer
            .tables
            .declare_subscriber("demo/k/2", Locality::Any, KeyForm::default(), sink())
            .expect_err("no room for a second pattern");
        assert!(matches!(refused.why, RegisterError::TableFull));
        assert_eq!(
            (observer.tables.subscribers().len(), keys.counts().refused),
            (1, 1),
            "(subscriptions held, keys the arena refused)"
        );
        assert!(observer.tables.undeclare_subscriber(first.handle).is_some());
        assert!(observer
            .tables
            .declare_subscriber("demo/k/2", Locality::Any, KeyForm::default(), sink())
            .is_ok());
    }

    /// A pending get gated on its keyexpr keeps that keyexpr in the key arena; one the arena has no
    /// room for is refused as a full table refuses it, while a get that accepts any key takes no
    /// key and is held. Its end gives the block back.
    #[test]
    fn a_placed_get_whose_key_finds_no_room_is_refused_as_a_full_table() {
        use crate::key_arena::block_bytes;

        let (mut requesters, keys) = requesters_in(
            &SessionLimits::defaults(),
            block_bytes("demo/q/1".len()).expect("short"),
        );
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

    /// A liveliness snapshot that ends leaves its marker, and draining the markers keeps the rows
    /// the region placed: the next snapshot is held in them.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn placed_liveliness_gets_keep_their_rows_across_a_drain() {
        let (mut requesters, _) = requesters_in(&SessionLimits::defaults(), PLACED_KEY_BYTES);
        let gets = &mut requesters.liveliness_gets;
        assert_eq!(gets.register(7, Some(10), reply_sink()), Ok(true));
        assert_eq!(gets.sweep_timed_out(11), 1);
        let drained: std::vec::Vec<u64> = gets.take_finalized().into_iter().collect();
        assert_eq!(drained, std::vec![7]);
        assert!(gets.take_finalized().is_empty());
        assert_eq!(
            gets.register(8, None, reply_sink()),
            Ok(true),
            "the drain kept the rows the region placed"
        );
    }

    /// A table of the build's profile answers a peer side of the static policy: a subscription
    /// registered after the peer's FUTURE interest is written to that peer when it reconciles.
    #[cfg(all(feature = "declare-subscriber", feature = "interest-future"))]
    #[test]
    fn a_table_writes_a_future_push_for_a_peer_of_another_policy() {
        let keys = crate::bounded::InlineKeys;
        let mut observer = SlotObserverOf::<HeapSinks>::with_limits(&SessionLimits::defaults());
        let mut peer = crate::pubsub::SubscriberPeer::<crate::bounded::Static>::default();
        let written = crate::declare_reply_sink::Recorder::default();
        let now = observer
            .tables
            .subscribers
            .respond_to_subscriber_interest_borrowed(
                crate::table_view::TableViewMut::new(&mut peer, &keys),
                crate::pubsub::SubInterestAsk {
                    interest_id: 7,
                    pattern: Some("demo/a"),
                    aggregate: false,
                    current: true,
                    future: true,
                },
                &written,
            );
        assert_eq!(now, 0, "nothing subscribes yet");
        assert_eq!(written.take(), ["final 7"]);
        let id = observer
            .tables
            .subscribers
            .register_sink("demo/a", Locality::Any, sink())
            .expect("a row is free");
        peer.reconcile(&keys, &observer.tables.subscribers, &written);
        assert_eq!(
            written.take(),
            [std::format!("decl {} demo/a 7", id.as_u64())]
        );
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

    /// Each watcher list of the observer takes the session's `MAX_DECL_OBSERVERS` rows, under the
    /// build's: a session that admits fewer watchers gives its lists fewer rows. Turned red by
    /// lists that take the build's value whatever the session's.
    #[test]
    fn a_watcher_lists_rows_are_the_sessions() {
        type App = SlotObserverOf<HeapSinks>;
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
    use super::placed_tests::TableSinks;
    use super::*;
    use crate::bounded::OnUse;
    use crate::limits::SessionLimits;
    use crate::locality::Locality;
    use crate::on_use::KeyBudget;
    use crate::registry_error::RegisterError;
    use crate::reply::ReplyHandle;
    use crate::reply_acceptance::ReplyAcceptance;
    use crate::reply_sink::{BoxedReplySink, ReplyRef};
    use crate::session_tables::{KeyForm, TableRows};
    use crate::sink::{BoxedSink, SampleRef};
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
        BoxedSink::new(|_sample: &SampleRef<'_>| {})
    }

    fn reply_sink() -> BoxedReplySink {
        BoxedReplySink::new(|_reply: &ReplyRef<'_>| {}, |_rid: RequestId| {})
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
        assert!(!observer.tables.subscribers_table().holds_rows());
        observer
            .tables
            .declare_subscriber("demo/a", Locality::Any, KeyForm::default(), sink())
            .expect("the one row is free");
        assert!(observer.tables.subscribers_table().holds_rows());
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
            type Tables<P: Storage> = SessionTables<super::placed_tests::BoxedRows, P>;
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
