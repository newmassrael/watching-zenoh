// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The places an engine lends an ABI for its objects of a session's entities: an engine whose
//! session reserves its memory at its open lays a place out for each entity its limits admit, so the
//! ABI's object for an entity lies in that session's memory and no other's ([`PlaceLender`]).

use core::ptr::NonNull;

use wz_session_core::cache_chunk::CacheTable;

/// How many kinds of entity an ABI may hold places of its own for ([`EntityKind`]).
pub const ENTITY_KINDS: usize = 14;

/// A kind of the session's own entities whose rows an ABI may hold a place of its own beside, one
/// for each the session's limit of the kind admits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    /// A publisher (`MAX_PUBLISHERS`).
    Publisher,
    /// A subscriber (`MAX_SUBSCRIPTIONS`).
    Subscriber,
    /// A queryable (`MAX_QUERYABLES`).
    Queryable,
    /// A liveliness token (`MAX_LOCAL_TOKENS`).
    Token,
    /// A liveliness subscriber (`MAX_LIVELINESS_SUBSCRIPTIONS`).
    LivelinessSubscriber,
    /// A querier (`MAX_QUERIERS`).
    Querier,
    /// A get the ABI holds pending until its last leg ends (`MAX_PENDING_QUERIES`).
    PendingGet,
    /// A liveliness get the ABI holds pending until its last leg ends
    /// (`MAX_PENDING_LIVELINESS_GETS`).
    PendingLivelinessGet,
    /// A matching listener of a publisher or a querier (`MAX_MATCHING_LISTENERS`).
    MatchingListener,
    /// A watch of what the peers declare and retract (`MAX_DECL_WATCHES`).
    DeclWatch,
    /// A listener told when a transport to a peer opens or closes
    /// (`MAX_TRANSPORT_EVENTS_LISTENERS`).
    TransportEventsListener,
    /// An advanced publisher (`MAX_ADVANCED_PUBLISHERS`).
    AdvancedPublisher,
    /// An advanced subscriber, owned or background (`MAX_ADVANCED_SUBSCRIBERS`).
    AdvancedSubscriber,
    /// A listener told when a link to a peer comes up or goes
    /// (`MAX_LINK_EVENTS_LISTENERS`).
    LinkEventsListener,
}

impl EntityKind {
    /// Every kind, in the order an engine lays their places out.
    pub const ALL: [Self; ENTITY_KINDS] = [
        Self::Publisher,
        Self::Subscriber,
        Self::Queryable,
        Self::Token,
        Self::LivelinessSubscriber,
        Self::Querier,
        Self::PendingGet,
        Self::PendingLivelinessGet,
        Self::MatchingListener,
        Self::DeclWatch,
        Self::TransportEventsListener,
        Self::AdvancedPublisher,
        Self::AdvancedSubscriber,
        Self::LinkEventsListener,
    ];

    /// Whether an ABI keeps a place of its own beside the kind's rows. A subscriber, a queryable, a
    /// token, a liveliness subscriber, a matching listener and a declaration watch keep none: their
    /// C handle is their engine and their row, the row holds their callback, and what an ABI lends
    /// of them (a key's loan) lies in the row's own words. Nor do a publisher and a querier, whose
    /// handles are their engine and their write filter, whose row keeps their key, its loan, their
    /// facts and a publisher's schema, nor a pending get of either kind, whose row holds its
    /// callback and how its end is told, nor a transport and a link events listener, whose handles
    /// are their engine and their id on their session's hub, whose row keeps their callback.
    pub const fn keeps_place(self) -> bool {
        !matches!(
            self,
            Self::Publisher
                | Self::Querier
                | Self::Subscriber
                | Self::Queryable
                | Self::Token
                | Self::LivelinessSubscriber
                | Self::PendingGet
                | Self::PendingLivelinessGet
                | Self::MatchingListener
                | Self::DeclWatch
                | Self::TransportEventsListener
                | Self::LinkEventsListener
        )
    }
}

/// One place a session lent the ABI for an entity of a kind ([`PlaceLender::claim_place`]), held by
/// the ABI's object of the entity: its first byte, aligned as the session's memory lays a place
/// out and holding the layout the open was given for the kind, and the kind. Neither copied nor
/// cloned, so a place is given back once, and only to the session and the kind that lent it, as
/// giving it back consumes it ([`PlaceLender::give_back_place`]).
#[derive(Debug, PartialEq, Eq)]
pub struct EntityPlace {
    base: NonNull<u8>,
    kind: EntityKind,
}

// SAFETY: a place is an address in a session's memory and its kind; the lender touches its bytes
// never and its flag only under the session's lock, so handing the place to another thread shares
// nothing.
unsafe impl Send for EntityPlace {}
// SAFETY: as for `Send`: a shared place is read only as an address.
unsafe impl Sync for EntityPlace {}

impl EntityPlace {
    /// The place at `base` a lender lent for an entity of `kind`.
    ///
    /// # Safety
    /// `base` is the first byte of a place the lender lent for `kind` now, and no other
    /// `EntityPlace` names it: the one token of the claim.
    pub unsafe fn lent(base: NonNull<u8>, kind: EntityKind) -> Self {
        Self { base, kind }
    }

    /// Where the place starts.
    pub fn as_ptr(&self) -> NonNull<u8> {
        self.base
    }

    /// The kind it was lent for.
    pub fn kind(&self) -> EntityKind {
        self.kind
    }
}

/// An engine that lends an ABI places for its objects of the session's entities, from memory the
/// session reserved at its open ([`crate::SessionApi::place_lender`]).
pub trait PlaceLender {
    /// A place for one of the session's entities of `kind`, closed or not: `None` when every one
    /// is lent, or when the open laid out none of the kind. A closed session's declaration is
    /// refused by the declaration itself, which answers it as it would with a place to spare.
    fn claim_place(&self, kind: EntityKind) -> Option<EntityPlace>;

    /// Give back `place`, closed or not, or hand it back untouched when it is no place this
    /// session lent. What the ABI kept at the place it lets go of first.
    fn give_back_place(&self, place: EntityPlace) -> Result<(), EntityPlace>;
}

/// An engine that keeps, in memory its session reserved at its open, the table of chunks its advanced
/// publishers' caches keep their samples in (`ADVANCED_CACHE_BYTES`): laid by the open over as many
/// chunks as those bytes hold, each cache a queue in it (`wz_session_core::cache_chunk`), lent to
/// one caller at a time under a lock of its own, so a cache's put copies its sample into the
/// session's memory and takes none of its own ([`crate::SessionApi::cache_chunks`]). The engine
/// reads none of what the caches write there.
pub trait CacheChunks {
    /// Call `with` with the table, closed or not: its chunks are the session's memory and not its
    /// state, and stand until the engine is let go. A session whose memory holds no chunk hands a
    /// table of none. `with` runs under a lock no other operation of the session takes, and calls
    /// into nothing that takes the table again.
    fn with_cache_table(&self, with: &mut dyn FnMut(&mut CacheTable));
}
