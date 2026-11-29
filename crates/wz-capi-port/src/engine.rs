// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a C ABI asks of a session's engine: [`SessionEngine`].
//!
//! The operations are those a single-threaded zenoh-pico client makes — publish, declare and
//! retract a subscriber, hold and release a key expression declaration, watch whether a peer
//! matches, filter writes nobody would receive, open and flush a batch — spelled in this crate's
//! vocabulary and session-core's types, so the ABI that calls them names no engine. An engine
//! implements the trait; an ABI holds `Arc<dyn SessionEngine>` and reaches the engine through
//! nothing else (`docs/capi-pico-on-coop-engine.md`, decision D1).
//!
//! The queryable joined when the cooperative engine answered queries, the get (over
//! session-core's `QueryOptions`) when it asked them, and the liveliness token and subscriber
//! when it held and heard them, the liveliness get when it asked for the ones alive, and the
//! faces (the snapshot of each and the watch of their coming and going) when a connectivity
//! plane and an admin space read them; a capability no second engine has yet (scouting, the
//! advanced publisher) is not here: an ABI module that needs one still names its engine, and
//! joins this trait when a second engine implements it.

use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::ops::Deref;

use wz_session_core::declare_form::{InterestAsk, RetractionKey};
use wz_session_core::face::{FaceEventSink, FaceLinkRow, FaceRowSink, FaceSnapshot};
use wz_session_core::link_restriction::LinkRestriction;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::{PlainPutParams, PublishOptions};
use wz_session_core::query_options::QueryOptionsOf;
use wz_session_core::query_sink::ReplyOut;
use wz_session_core::reply_sink::DeadlineTold;
use wz_session_core::sample::TimestampHint;
use wz_session_core::session_tables::{KeyexprHandle, KeyexprRef};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::wire_id::EntityId;

use crate::cancellation::CancellableFan;
use crate::decl_watch::{DeclPlane, DeclWatchId, DeclWatchSink};
use crate::declare_request::{DeclareRefusal, DeclareRequest, DeclaredFiltered, FilteredRequest};
use crate::entity_place::{CacheBytes, PlaceLender};
use crate::held_key::SessionKeys;
use crate::peers::PeerIdentity;
use crate::{
    BatchStep, Declared, EntityRow, FanoutError, FilterId, FilterPlane, FilteredPut, HeldQueryId,
    HoldRefused, KeyHold, LinksNotHonoured, LivelinessSink, MatchId, MatchingSink, QueryableSink,
    Refusal, ReplyCallback, SubscriberSink, Tick, TickerId, WireKey,
};

/// Why [`SessionEngine::redeclare`] told no peer anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedeclareRefusal {
    /// The engine keeps no record of what the session declared, so it has nothing to send again.
    Unsupported,
    /// The session is closed.
    Closed,
}

/// What a hold on a key expression declaration asks of its session ([`crate::KeyHold`]): the
/// engine's own count of the declaration's holders. Apart from [`SessionEngine`], so a hold names
/// its session by these two operations alone, and a build whose doors reach the engine as its own
/// type makes no table of every operation of the session for it.
///
/// A hold names the declaration by its row, generation and all, not by its id: a declaration
/// retracted whatever held it leaves its id to a later one once the ids wrap, and a hold of the
/// first is then no hold of the second.
pub trait KeyHolds: Send + Sync {
    /// Let go of one hold on the declaration in row `row`; the last one retracts it. A row that
    /// went, whatever row took its slot since, is let go of by nothing.
    fn release_keyexpr(&self, row: KeyexprHandle);

    /// Take one more hold on the declaration in row `row`, which a holder already holds, so it
    /// stays declared until this hold is let go too ([`Self::release_keyexpr`]); nothing goes on
    /// the wire. The engine's count is the one count of a declaration's holders. Refused, taking
    /// none, when the count holds as many as it can ([`HoldRefused::Full`]), or when the row went
    /// or the session is closed ([`HoldRefused::Gone`]). Every engine states it: one that held a
    /// declaration and did not count this would retract it before its last holder let go.
    fn retain_keyexpr(&self, row: KeyexprHandle) -> Result<(), HoldRefused>;

    /// The declaration in row `row` when it declares the first bytes of `key`: its id and how many
    /// bytes of `key` it covers, read in the session's tables
    /// ([`SessionTables::declared_prefix`](wz_session_core::session_tables::SessionTables::declared_prefix)).
    /// `None` for a row that went, one that declares another key, or a closed session: the key is
    /// then named whole. The one reading of a lent key's declaration, which names its row and no
    /// session, so a row another session's holder named is judged by what this session declares.
    fn declared_prefix(
        &self,
        row: KeyexprHandle,
        key: &str,
    ) -> Option<(wz_session_core::wire_id::ExprId, usize)>;

    /// Told of a hold taken (`1`) or given back (`-1`) at its row's address
    /// ([`KeyHold::placed_at`](crate::KeyHold::placed_at)), or handed to the session's record of
    /// an entity ([`KeyHold::handed_over`](crate::KeyHold::handed_over), `-1`), which reaches
    /// the session no other way: for an engine that keeps a tally of the holds it handed out.
    /// Nothing, the provided answer, for one that keeps none.
    fn counted_at_row(&self, change: isize) {
        let _ = change;
    }
}

/// The periodic jobs a session runs ([`crate::Ticker`]). Apart from [`SessionEngine`] for the
/// reason [`KeyHolds`] is.
pub trait Tickers: Send + Sync {
    /// Run `tick` every `period_ms` on the engine's own clock, until it answers `false` or
    /// [`Self::stop_ticker`] is called with the id returned. At least a millisecond: a shorter
    /// period is raised to it, so a job cannot make the engine spin.
    ///
    /// The first run is one period after the call, and each next one a period after the previous
    /// run ended, so a slow tick is not run again at once to catch up. A tick runs outside the
    /// engine's locks and never alongside itself. WHERE it runs is the engine's: a runtime that
    /// has tasks runs it in one; the cooperative engine runs it from the call that steps the
    /// session, so a tick is as late as the program is slow to step. Refused when the session's
    /// table of jobs is full or the session is closed, and with [`Refusal::NotBuilt`] by an
    /// engine with no periodic jobs in this build, which is the provided answer.
    fn start_ticker(&self, period_ms: u64, tick: Tick) -> Result<TickerId, Refusal> {
        let _ = (period_ms, tick);
        Err(Refusal::NotBuilt)
    }

    /// End the periodic job `id`. A tick already running is not interrupted, and none starts
    /// after this returns. Ending one already ended, or one never started, does nothing.
    fn stop_ticker(&self, id: TickerId) {
        let _ = id;
    }
}

/// Who a declaration is reachable by: the localities its origin may be (`allowed_origin`) and the
/// links it is declared on (`links`).
#[derive(Debug, Clone, Copy)]
pub struct DeclarationReach {
    /// The localities a matching message may come from.
    pub allowed_origin: Locality,
    /// The links the declaration is made on.
    pub links: LinkRestriction,
}

/// What a liveliness get is asked with ([`SessionEngine::liveliness_get_on_wire`]), built by the
/// door that asks it and carried whole by every engine's issue of the get.
#[derive(Clone, Copy)]
pub struct LivelinessGetAsk<'a> {
    /// The key expression the alive tokens are asked on.
    pub keyexpr: &'a str,
    /// How the wire names `keyexpr`.
    pub wire: &'a WireKey,
    /// How long the get stands, in milliseconds: `0` is the platform default, never none.
    pub timeout_ms: u32,
    /// How a get its timeout ended is told: by zenoh's timeout reply before its end, or by its end
    /// alone.
    pub told: DeadlineTold,
}

/// The operations a C ABI's client surface makes on one session, whatever engine runs it.
///
/// Every method takes `&self`: an engine is shared between the C session handle and every entity
/// declared on it (a publisher, a subscriber, a declared key expression each hold it), and the
/// C program may call in from any thread. Releases run outside the engine's locks, so a C
/// `drop(context)` reached from one may re-enter the session.
pub trait SessionEngine: KeyHolds + Tickers + Send + Sync + 'static {
    /// Whether the session has been closed. Every operation after that answers as a closed
    /// session does: nothing is sent and nothing is declared.
    fn is_closed(&self) -> bool;

    /// The session's own zid, as its handshake carries it.
    fn session_zid(&self) -> SessionZid;

    /// The session's own zid, zero-padded to 16 bytes: [`Self::session_zid`] in the form a
    /// C ABI's id holds, so the two cannot disagree.
    fn zid(&self) -> [u8; 16] {
        self.session_zid().to_padded()
    }

    /// The engine's own clock, in whole milliseconds since an epoch of its choosing: monotonic,
    /// and the one its periodic jobs ([`Tickers::start_ticker`]) and its deadlines run on. A caller
    /// that measures how long ago it last heard of something (a source's retention, say) reads it
    /// here and compares two readings of this one engine, never with another clock.
    fn now_ms(&self) -> u64;

    /// A fresh entity id, for the source info and the global id of what the C program declares,
    /// from the one space every declaration of the session is numbered from; `None` once the
    /// session has handed out every `u32` id, rather than an id a live entity may still hold
    /// (`wz_session_core::wire_id::next_u32_id`).
    fn next_entity_id(&self) -> Option<EntityId>;

    /// The established peer with the least key at or past `from`, and its key: its zid and the
    /// role it announced, the role in its 2-bit wire form (0 router, 1 peer, 2 client), so the
    /// split between zenoh-pico's `z_info_routers_zid` and `z_info_peers_zid` is made at the ABI,
    /// where pico makes it. A link whose handshake has not completed is not listed.
    ///
    /// One peer a call, so a reader copies each identity out with nothing of the session held and
    /// acts on it (a C callback) after: [`crate::each_peer`] walks them, asking from `0` and then
    /// from each key answered plus one. The key is the engine's own. Where it is stable for the
    /// life of a peer's link, a walk reads each peer that stands throughout it once; where it is a
    /// position, a peer that goes during the walk may hide the one after it from that walk.
    fn next_peer(&self, from: u64) -> Option<(u64, PeerIdentity)>;

    /// The member with the least key at or past `from` of the multicast groups the session
    /// joined, and its key: its zid, as its group's member table holds it, whatever role it
    /// announced. zenoh-pico lists each of them as a peer of its multicast transport
    /// (`vendor/zenoh-pico/src/transport/multicast.c` @ `void _zp_multicast_fetch_zid(`). A
    /// group's members are not [`Self::next_peer`]'s, whose split by role is a link's. Read one at
    /// a time as [`Self::next_peer`] is ([`crate::each_group_member`]). An engine that joins no
    /// group has none, the provided answer.
    fn next_group_member(&self, from: u64) -> Option<(u64, SessionZid)> {
        let _ = from;
        None
    }

    /// Ask every multicast group the session joined to send its JOIN now, between two beacons,
    /// which then keeps its cadence from it (zenoh-pico's `zp_send_join`): how many groups were
    /// asked, `0` for a session that joined none. A closed session asks nothing and is refused
    /// ([`Refusal::Closed`]). An engine that joins no group asks none, the provided answer.
    fn send_join_on_groups(&self) -> Result<usize, Refusal> {
        Ok(0)
    }

    /// A snapshot of every established face: the peer's identity and the negotiated booleans of
    /// its transport, and the links under it. One entry for each transport a connectivity plane
    /// lists, a joined group's members included where the engine joins groups. A face whose
    /// handshake has not completed is not listed, as with
    /// [`crate::PeerLists::peer_identities`]. An engine built without the connectivity plane lists
    /// none, which is the provided answer.
    fn face_snapshots(&self) -> Vec<FaceSnapshot> {
        Vec::new()
    }

    /// The row at cursor `at` of the established faces' links: each face's links in order, the
    /// faces in the order [`Self::face_snapshots`] lists them; `None` past the last. A caller
    /// walks the faces by asking `0`, `1`, ... until `None`. The session's lock is held only
    /// while the one row is read, and the row holds everything in itself, so a caller may hand
    /// each to a program's callback between two calls. A face that comes up or goes down between
    /// two calls may be skipped or met twice: a reader that must miss none watches the faces
    /// ([`Self::watch_faces`]) before it walks them, and the watch's events cover the difference.
    /// The provided answer reads [`Self::face_snapshots`] for each row; an engine that reserves
    /// its memory answers from its faces in place.
    fn face_link_at(&self, at: usize) -> Option<FaceLinkRow> {
        let mut at = at;
        for face in self.face_snapshots() {
            // Past this face's links the cursor moves on by them; within them it is the row.
            match at.checked_sub(face.links.len()) {
                Some(rest) => at = rest,
                None => return FaceLinkRow::of_snapshot(&face, at),
            }
        }
        None
    }

    /// Begin a history of the faces for a watcher being registered, and hand `register` the
    /// number its watcher starts at ([`wz_session_core::face::NumberedRow::at`]): the changes
    /// numbered below it were taken out to be told, and the faces as they left them are read with
    /// [`Self::announced_face_link_at`]; the watcher is owed every change numbered at it and past.
    /// `register` is called once, in the engine's span in which no change is taken out, so a
    /// watcher it puts where the hand-out reads its watchers misses none and is told none twice;
    /// it takes no lock of the engine's. Until [`Self::end_face_history`] nothing is handed out,
    /// so the faces read stay as announced while the history is read with no lock held, and a
    /// history's reader may call into the session. The provided answer, for an engine that tells
    /// no change, starts at `0`.
    fn begin_face_history(&self, register: &mut dyn FnMut(u64)) {
        register(0);
    }

    /// The row at cursor `at` of the faces as the changes taken out before the history begun with
    /// [`Self::begin_face_history`] left them, read as [`Self::face_link_at`] reads the faces that
    /// stand; `None` past the last. The provided answer, for an engine that tells no change, reads
    /// the faces that stand.
    fn announced_face_link_at(&self, at: usize) -> Option<FaceLinkRow> {
        self.face_link_at(at)
    }

    /// End a history begun with [`Self::begin_face_history`], and hand out what waited for it.
    /// The provided answer does nothing.
    fn end_face_history(&self) {}

    /// Tell `sink` each time a face comes up or goes down, from now on, and answer the id that
    /// stops it ([`Self::unwatch_faces`]). The sink runs where the session hands out its
    /// callbacks and never under the session's lock, so it may reach back into the session.
    /// Refused, with `sink` let go of, on a closed session, which no face comes up on, and with
    /// [`Refusal::NotBuilt`] by an engine built without the connectivity plane, which is the
    /// provided answer. An engine that tells its faces a row at a time answers it by gathering
    /// each face's rows into its snapshot ([`crate::face_rows::snapshots_of_rows`]).
    fn watch_faces(&self, sink: FaceEventSink) -> Result<u64, Refusal> {
        let _ = sink;
        Err(Refusal::NotBuilt)
    }

    /// Tell `sink` each time a face comes up or goes down, from now on, a row at a time: each of
    /// its links in order, or the one row of a face with none, and answer the id that stops it
    /// ([`Self::unwatch_faces`]). Where the sink runs and when the watch is refused are as for
    /// [`Self::watch_faces`], and [`Refusal::TableFull`] by an engine whose table of watchers is
    /// at its bound. Each row carries the number of its change, in the sequence a history starts
    /// in ([`Self::begin_face_history`]): an engine that writes its rows in place numbers them as
    /// it hands them out, with nothing allocated for an event, and one that tells snapshots
    /// numbers them in the record of its faces (`face_record`, a host's). The provided answer is
    /// [`Refusal::NotBuilt`], as for [`Self::watch_faces`].
    fn watch_face_rows(&self, sink: FaceRowSink) -> Result<u64, Refusal> {
        let _ = sink;
        Err(Refusal::NotBuilt)
    }

    /// Stop the face watch `id`, of snapshots or of rows: `true` when one was registered under
    /// it.
    fn unwatch_faces(&self, id: u64) -> bool {
        let _ = id;
        false
    }

    /// Tell `sink` what the peers of the session declare and retract of the kind `plane` names,
    /// on every link the session holds and every link that comes up later, until
    /// [`Self::undeclare_decl_watch`] is called with the id answered ([`crate::decl_watch`]).
    /// Refused, with `sink` let go of and nothing installed: [`Refusal::NotBuilt`] by an engine
    /// that does not watch, which is the provided answer (a watch that was taken and never told
    /// anything would read as peers that declare nothing), or by one built without the plane of
    /// the kind asked for; [`Refusal::Closed`] on a closed session; [`Refusal::TableFull`] when the
    /// session's table of observers of what a peer declares is at its bound
    /// (`MAX_DECL_OBSERVERS`).
    fn declare_decl_watch(
        &self,
        plane: DeclPlane,
        sink: DeclWatchSink,
    ) -> Result<DeclWatchId, Refusal> {
        let _ = (plane, sink);
        Err(Refusal::NotBuilt)
    }

    /// Stop the declaration watch `id` and let go of its sink: `true` when one was declared under
    /// it. A call in flight finishes; none starts after this returns.
    fn undeclare_decl_watch(&self, id: DeclWatchId) -> bool {
        let _ = id;
        false
    }

    /// Whether a link of the session may name a key otherwise than the [`WireKey`] an ABI hands
    /// over: the session holds key ids every node of the deployment shares, or a key-wire form
    /// other than `declared` is the session's or a link's. Each link then names the key as its
    /// own form says ([`wire_on_link`](crate::wire_on_link)), so an ABI that would send a
    /// declared id straight to every link (a declared publisher's plain put) goes the general
    /// way instead. The provided answer is no, an engine with none of it.
    #[cfg(feature = "shared-key-ids")]
    fn names_keys_by_link(&self) -> bool {
        false
    }

    /// The graph of each region the node's admin space answers a `linkstate` query for, as text
    /// by the region's name. An engine that holds no such graph lists none, which is the
    /// provided answer.
    fn linkstate_regions(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    /// The locators this node's listeners actually got, without the loopback ones: where a
    /// neighbour can dial it. A node that listens on nothing, and an engine that listens on
    /// nothing at all, has none, which is the provided answer.
    fn listen_locators(&self) -> Vec<String> {
        Vec::new()
    }

    /// The next timestamp off this node's clock, strictly after the one before, or `None` for a
    /// node that holds no clock, which is the provided answer.
    fn node_timestamp(&self) -> Option<TimestampHint> {
        None
    }

    /// What the session's receive path has counted: the transport messages and how they were
    /// spaced, over every link under it, for the node's resource snapshot. `None` from an engine
    /// built without the `resource-snapshot` feature, which is the provided answer, and from one
    /// with no counter; a reader asks again for each snapshot and takes windows by subtraction,
    /// since every count is cumulative.
    fn message_reading(&self) -> Option<wz_session_core::resource_snapshot::BuildMessageReading> {
        None
    }

    /// Tell the peer of every link that is up everything the session holds again (its
    /// subscriptions, queryables, tokens and interests), as a link that has just come up is told,
    /// at the pace the session's snapshot states. The count of links told. An engine that keeps
    /// no record of what it declared answers [`RedeclareRefusal::Unsupported`], the provided
    /// answer.
    fn redeclare(&self) -> Result<usize, RedeclareRefusal> {
        Err(RedeclareRefusal::Unsupported)
    }

    /// Whether any connected peer is a ROUTER — zenoh-pico's `_z_session_has_router_peer`, the
    /// condition under which a peer-mode session sends Interests at all.
    fn has_router_peer(&self) -> bool;

    /// Publish `payload` on `keyexpr`, naming it on the wire as `wire` says, with `opts`. The
    /// count of deliveries, or why nothing could have carried it.
    fn publish_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError>;

    /// Whether some peer negotiated shared memory, so that a payload put into shared memory is
    /// sent to someone as a descriptor. The provided answer is no, which is right for an engine
    /// with none.
    #[cfg(feature = "transport-shm")]
    fn has_shm_peer(&self) -> bool {
        false
    }

    /// [`Self::publish_on_wire_all`] for a payload that is a buffer of shared memory some owner of
    /// a segment holds: a peer that negotiated shared memory is sent the buffer's descriptor and
    /// any other the bytes it holds, and a subscriber of this session is handed the buffer. The
    /// provided answer is the bytes, which is right for an engine with no shared memory.
    #[cfg(feature = "transport-shm")]
    fn publish_shm_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: wz_session_core::extshm::ShmSendHandle,
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        self.publish_on_wire_all(keyexpr, wire, payload.bytes(), opts)
    }

    /// Declare the entity `request` names on its own key, in one body for every kind: the key's
    /// own declaration first, whole or up to its non-wild prefix as the request states (none for
    /// an empty prefix, and the caller's own when its key is that declaration already), then the
    /// entity, announced and recorded as its kind's declaration below is, its row taking over the
    /// hold the key's declaration took, so no hold is taken twice and none is given back while the
    /// entity stands.
    ///
    /// Refused with nothing held and nothing left declared, the request's callback let go of: at
    /// the key ([`DeclareRefusal::Key`]) for a key longer than a row of the session holds, checked
    /// before anything is sent, or a declaration the session refuses; at the entity
    /// ([`DeclareRefusal::Entity`]) as its kind's declaration is refused, the key's declaration
    /// given back. Every engine carries it out with its own declarations of the kinds and its own
    /// count of a declaration's holders, so none overrides it.
    ///
    /// Out of line: every declaring door of an ABI calls it with its own kind, and each copy
    /// inlined there would carry the key step again.
    #[inline(never)]
    fn declare_entity(
        &self,
        request: DeclareRequest<'_>,
    ) -> Result<Declared<EntityRow>, DeclareRefusal> {
        crate::declare_request::declare(self, request)
    }

    /// Declare the entity that writes through a write filter `request` names (a publisher, a
    /// querier), in zenoh-pico's order: the declaration of its whole key, as
    /// [`Self::declare_entity`] makes it, then its own id ([`Self::next_entity_id`]), then its
    /// write filter ([`Self::declare_write_filter`]), named by that declaration, asking the peers
    /// as the request's [`InterestRule`](crate::InterestRule) says on this session now, and whose
    /// record takes over the hold the key's declaration took.
    ///
    /// Refused with nothing held and nothing left declared: at the key
    /// ([`DeclareRefusal::Key`]) as [`Self::declare_entity`] is; for want of an id
    /// ([`DeclareRefusal::Id`]); at the filter ([`DeclareRefusal::Entity`]) as
    /// [`Self::declare_write_filter`] refuses it, the key's declaration given back. Every engine
    /// carries it out with its own write filter, so none overrides it.
    ///
    /// Out of line, as [`Self::declare_entity`] is.
    #[inline(never)]
    fn declare_filtered(
        &self,
        request: FilteredRequest<'_>,
    ) -> Result<DeclaredFiltered, DeclareRefusal> {
        crate::declare_request::declare_filtered(self, request)
    }

    /// Declare a subscriber on `keyexpr`, announced as `wire`, receiving what `allowed_origin`
    /// admits through the callback `sink`, which the engine lets go of once it is done with it,
    /// after its last call has returned. `retraction` is the key its undeclaration names beside
    /// its id, when the declaring ABI's reference library names one.
    ///
    /// Refused, with `sink` let go of, nothing declared and nothing sent, as every declaration
    /// of the port is: [`Refusal::NoEntityId`] once the session has handed out every declaration
    /// id it can put on the wire, rather than an id a live declaration may still hold being
    /// handed out again; a full table, a key the session cannot hold, or a closed session.
    ///
    /// Declared, it answers its row ([`EntityRow`]) with its key as the engine keeps it
    /// ([`Declared::key`]): its text where the engine's record of the subscription holds it, and
    /// the declaration the record holds that the key begins with, when it holds one; valid until
    /// the subscriber is retracted. A liveliness subscriber's declaration answers the same.
    fn declare_subscriber_on_wire(
        &self,
        keyexpr: &str,
        wire: WireKey,
        allowed_origin: Locality,
        retraction: Option<RetractionKey>,
        sink: SubscriberSink,
    ) -> Result<Declared<EntityRow>, Refusal>;

    /// Retract the subscriber `row` names, a liveliness subscriber too, whose row names its own
    /// table. Returns once the callback the declaration was given has been let go of, its drop
    /// run, as zenoh-pico's undeclare waits for the callbacks in flight (`_z_sync_group_wait`),
    /// unless this thread delivers for this engine now
    /// ([`crate::EngineDeliveries::delivers_here`]: inside any callback of this session), which
    /// returns at once and leaves the callback to the call that ends last. From inside a callback of
    /// another session it waits. The engine keeps this, so every ABI over it means the same.
    /// Retracting one already retracted, or naming the row of another kind, does nothing.
    fn undeclare_subscriber(&self, row: EntityRow);

    /// The id the wire names the entity `row` names by, read off the engine's record of it: what
    /// zenoh-pico's `z_subscriber_id` and `z_queryable_id` answer, and an advanced subscriber's
    /// identity. `None` for an entity retracted, and for one of a closed session, which zenoh-pico
    /// answers as the null id. The provided answer is an engine's that names its entities by
    /// their ids ([`EntityRow::by_id`]).
    fn entity_id_of(&self, row: EntityRow) -> Option<EntityId> {
        if self.is_closed() {
            return None;
        }
        row.as_id()
    }

    /// Hold a declaration of `keyexpr`, declaring it if no one holds it yet: the hold, which
    /// names its mapping id and its row. Refused when the session has no id left to give
    /// ([`Refusal::NoEntityId`]), no row or key room left, or is closed; and with
    /// [`Refusal::NotBuilt`] by an engine that names every key whole and holds no declaration.
    fn acquire_keyexpr(&self, keyexpr: &str) -> Result<KeyHold, Refusal>;
    /// Where the C ABI's objects keep their keys when the session keeps a key arena: each text
    /// once, in a block every holder counts, shared with any key of the same text the arena keeps.
    /// `None`, the provided answer, from an engine that keeps none, whose callers keep a copy of
    /// their own.
    fn key_arena(&self) -> Option<&dyn SessionKeys> {
        None
    }

    /// Where the C ABI's objects of the session's entities lie when the session's memory lays
    /// places out for them at its open: one for each entity its limits admit, so one session's
    /// entities spend no other's. `None`, the provided answer, from an engine whose sessions keep
    /// no such places, whose ABI places its objects itself.
    fn place_lender(&self) -> Option<&dyn PlaceLender> {
        None
    }

    /// The ring the session's advanced publishers' caches keep their samples in, when the session
    /// reserves one at its open. `None`, the provided answer, from an engine whose sessions keep
    /// none, whose caches keep their samples on the heap.
    fn cache_bytes(&self) -> Option<&dyn CacheBytes> {
        None
    }

    /// Tell `sink` whether anything a write filter on `plane` counts matches `keyexpr`, now and
    /// each time that changes: a peer's subscriber, or its queryable (only a complete one when
    /// `plane` requires it); with `count_local`, the session's own too. It counts what that
    /// filter counts, because zenoh-pico's matching listener is its entity's write filter's
    /// callback (`vendor/zenoh-pico/src/api/api.c` @
    /// `_z_matching_listener_register(&_listener_id, _Z_RC_IN_VAL(&sess_rc), &querier->_filter.ctx,`)
    /// and zenoh's querier asks for complete queryables when its target is `ALL_COMPLETE`.
    ///
    /// A refused listener answers why, with `sink` already let go of and nothing asked of a peer:
    /// the caller has no listener to retract.
    fn declare_matching_listener(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: MatchingSink,
        count_local: bool,
    ) -> Result<MatchId, Refusal>;

    /// [`Self::declare_matching_listener`] for an entity whose `locality` says whose declarations
    /// count: the peers' (`Remote`), the session's own (`SessionLocal`), or both (`Any`), as
    /// upstream's matching status reads an entity by the destination it was declared with. A
    /// listener of the session's own entities alone asks no peer. [`Refusal::NotBuilt`] from an
    /// engine with no such listener in this build, which is the provided answer.
    fn declare_matching_listener_in(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: MatchingSink,
        locality: Locality,
    ) -> Result<MatchId, Refusal> {
        let _ = (plane, keyexpr, sink, locality);
        Err(Refusal::NotBuilt)
    }

    /// Whether anything `plane` counts matches `keyexpr`, from the declarations `locality` admits,
    /// read now: the one-shot twin of [`Self::declare_matching_listener_in`], which never says
    /// otherwise than its listener last did. `None` from an engine with no such status in this
    /// build, which is the provided answer.
    fn matching_status(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        locality: Locality,
    ) -> Option<bool> {
        let _ = (plane, keyexpr, locality);
        None
    }

    /// [`Self::declare_matching_listener`] of what write filter `filter` counts, on its key and with
    /// its count of the session's own, as the engine keeps them for the filter, so the filter's
    /// holder keeps no copy of them. An engine that keeps the filter's answer reads it for the
    /// listener and asks the peers nothing more, as zenoh-pico's listener is a callback of its
    /// entity's filter; the holder stops its listeners before the filter.
    /// [`Refusal::Closed`] when `filter` names no filter, as for anything of a closed session.
    fn declare_filter_matching_listener(
        &self,
        filter: FilterId,
        sink: MatchingSink,
    ) -> Result<MatchId, Refusal>;

    /// Stop the matching listener `id`.
    fn undeclare_matching_listener(&self, id: MatchId);

    /// Declare a write filter on `keyexpr` (named on the wire as `wire`) that counts the
    /// declarations `plane` names, asking the peers as `ask` says or not at all; with
    /// `count_local`, the session's own entities count too.
    ///
    /// The filter's Interest takes the session's next entity id whether it is sent or not, as
    /// zenoh-pico's does (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `intr._id = _z_get_entity_id(zn);`), so it is refused once the session has handed out every
    /// id ([`Self::next_entity_id`]): a filter that could not ask would hold every write back. A
    /// refused filter answers why, with nothing held, asked or numbered. `ask` is lent: an engine
    /// copies the rest of the key it names only where it keeps one of its own.
    ///
    /// The record of the filter keeps `keyexpr` and holds the declaration `wire` names, as a
    /// subscriber's record holds its key's, until the filter is undeclared: the entity keeps no
    /// copy of its key and lends it from the record, as the declaration answers it with the id
    /// ([`Declared::key`]), its text and the declaration the record holds that the key is named
    /// by, when it holds one. The caller holds that declaration through the call; a count with no
    /// room for the record refuses the filter ([`Refusal::KeyHoldsFull`]). A caller that hands
    /// the record the hold it took of that declaration ([`WireKey::handing_own`] of the
    /// declaration `wire` names) has the record keep it as its own, taking none and refusing no
    /// full count for it; a refused filter leaves the hold with the caller.
    fn declare_write_filter(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        wire: &WireKey,
        ask: Option<InterestAsk<'_>>,
        count_local: bool,
    ) -> Result<Declared<FilterId>, Refusal>;

    /// Whether filter `id` says nothing matches, so a write is not sent (zenoh-pico's
    /// `_z_write_filter_active`).
    fn write_filter_active(&self, id: FilterId) -> bool;

    /// Whether filter `id` holds a write back on this session: it says nothing matches and the
    /// session has no group a write must reach regardless.
    fn write_filter_holds_back(&self, id: FilterId) -> bool;

    /// Drop write filter `id`.
    fn undeclare_write_filter(&self, id: FilterId);

    /// Send a plain Put through write filter `filter` on the key the declaration `declared` names
    /// (or the literal `keyexpr` when its id is `0`), sent from `params`. The declaration is read
    /// at the row it names while that row holds its id.
    fn put_plain_filtered(
        &self,
        filter: FilterId,
        keyexpr: &str,
        declared: KeyexprRef,
        payload: &[u8],
        params: &PlainPutParams,
    ) -> FilteredPut;

    /// State how a write of the entity holding write filter `filter` that brings nothing of its
    /// own goes the plain way: the facts it is sent from and the declaration naming its whole key,
    /// or `None` for the general way. Stated once, when the entity is declared; the filter's row
    /// keeps it, so no caller keeps a plain form of its own. Every engine states what it does
    /// with it, so none sends a bare write the general way by omission.
    fn keep_write_filter_plain(
        &self,
        filter: FilterId,
        plain: Option<(PlainPutParams, KeyexprRef)>,
    );

    /// Publish what an entity holding write filter `filter` writes: the one entry a declared
    /// entity's put and delete go through. Nothing is sent when the filter holds the write back
    /// (`Suppressed`, answered as a success as zenoh-pico answers it). A write with `opts` goes
    /// the general way ([`Self::publish_on_wire_all`]). One with none brings nothing of its own:
    /// it goes the plain way its filter's row keeps ([`Self::keep_write_filter_plain`]), or is
    /// answered `NotPlain`, nothing sent, for the caller to send it the general way.
    fn publish_filtered(
        &self,
        filter: FilterId,
        keyexpr: &str,
        wire: &WireKey,
        payload: &[u8],
        opts: Option<&PublishOptions>,
    ) -> FilteredPut;

    /// Whether the session has a transport to carry a batch window: a face, or a listener that
    /// takes one. This is zenoh-pico's `_z_transport_get_common` being non-NULL, which its three
    /// `zp_batch_*` answer `_Z_ERR_TRANSPORT_NOT_AVAILABLE` for when it is not (a client whose
    /// link is gone, until it reconnects). The provided answer is `true`, for an engine with no
    /// notion of a session without a transport.
    fn has_transport(&self) -> bool {
        true
    }

    /// Take `step` on the batch window of each of the session's links (zenoh-pico's
    /// `zp_batch_start`, `zp_batch_flush` and `zp_batch_stop`): how many windows took it. One
    /// walk of the links for the three steps.
    fn batch_all(&self, step: BatchStep) -> usize;

    /// Declare a queryable on `keyexpr`, announced as `wire` (`complete` as its declaration says),
    /// answering the queries `allowed_origin` admits through `sink`, which the queryable's row keeps
    /// and calls with the holder of the face each query came in on. `retraction`
    /// is the key its undeclaration names beside its id, when the declaring ABI's reference
    /// library names one. Refused as [`Self::declare_subscriber_on_wire`] is, and with
    /// [`Refusal::NotBuilt`] by an engine with no queryable in this build, which is the provided
    /// answer.
    ///
    /// The record of the queryable keeps `keyexpr` and holds the declarations `wire` and
    /// `retraction` name until the queryable is retracted: the entity keeps no copy of its key and
    /// lends it from the record, as the declaration answers it with the row ([`Declared::key`]).
    fn declare_queryable_on_wire(
        &self,
        keyexpr: &str,
        wire: WireKey,
        complete: bool,
        allowed_origin: Locality,
        retraction: Option<RetractionKey>,
        sink: QueryableSink,
    ) -> Result<Declared<EntityRow>, Refusal> {
        let _ = (keyexpr, wire, complete, allowed_origin, retraction, sink);
        Err(Refusal::NotBuilt)
    }

    /// Retract the queryable `row` names. Retracting one already retracted, one never declared,
    /// or naming the row of another kind, does nothing.
    fn undeclare_queryable(&self, row: EntityRow) {
        let _ = row;
    }

    /// Answer the kept query `id` ([`crate::QueryHolder::keep_query`]) now, with what `answer`
    /// writes into a responder built as its handler's was (the replies its parameters accept and
    /// its QoS, which the engine keeps, and `key`, the query's key, which the caller keeps), on
    /// the route it came in on. A query no longer kept, one of a closed session and one whose link
    /// has since been lost send nothing; an engine that keeps no query answers nothing, which is
    /// the provided answer.
    fn reply_held(&self, id: HeldQueryId, key: &str, answer: &mut dyn FnMut(&mut dyn ReplyOut)) {
        let _ = (id, key, answer);
    }

    /// Let go of one keep of query `id`: its last hold sends the query's `ResponseFinal` when
    /// its dispatch owes one, and gives back what the keep held of it. Each keep is released once;
    /// what a closed session keeps goes with its memory. The provided answer does nothing.
    fn release_held(&self, id: HeldQueryId) {
        let _ = id;
    }
    /// Ask which liveliness tokens are alive on the key `ask` names (on the wire as its `wire`):
    /// one leg per peer the engine reaches, each ended by its peer's DeclFinal, its `timeout_ms`
    /// or the loss of its link. Its replies are token declarations, with the token's key as the
    /// reply's; a get its timeout ended is told so as its `told` says. `callback` and `fan` are
    /// as [`Self::get_on_wire`]'s: the get's one callback, dropped once when the get is over, and
    /// the fan its legs are tagged with. The number of legs issued, `0` for a get that reached
    /// nobody; refused as [`Self::get_on_wire`] is, and with [`Refusal::NotBuilt`] by an engine
    /// with no liveliness get in this build, which is the provided answer.
    fn liveliness_get_on_wire(
        &self,
        ask: LivelinessGetAsk<'_>,
        fan: Option<&CancellableFan>,
        callback: ReplyCallback,
    ) -> Result<usize, Refusal> {
        let _ = (ask, fan, callback);
        Err(Refusal::NotBuilt)
    }

    /// Declare a liveliness token on `keyexpr`, announced as `wire`, to every peer the session
    /// reaches now and later. `retraction` is the key its undeclaration names beside its id,
    /// when the declaring ABI's reference library names one. Refused as
    /// [`Self::declare_subscriber_on_wire`] is, and with [`Refusal::NotBuilt`] by an engine with
    /// no liveliness in this build, which is the provided answer.
    ///
    /// The record of the token holds the declarations `wire` and `retraction` name until the
    /// token is retracted, so the entity keeps none of its own.
    fn declare_liveliness_token_on_wire(
        &self,
        keyexpr: &str,
        wire: WireKey,
        retraction: Option<RetractionKey>,
    ) -> Result<EntityRow, Refusal> {
        let _ = (keyexpr, wire, retraction);
        Err(Refusal::NotBuilt)
    }

    /// Retract the token `row` names, which tells the peers' liveliness subscribers it is gone.
    /// Retracting one already retracted, one never declared, or naming the row of another kind,
    /// does nothing.
    fn undeclare_liveliness_token(&self, row: EntityRow) {
        let _ = row;
    }

    /// Subscribe to the liveliness tokens the peers hold on `keyexpr`, asking for them as `wire`
    /// names it, through the callback `sink`; with `history`, the tokens already alive are
    /// delivered first. It is a subscriber like any other to retract
    /// ([`Self::undeclare_subscriber`]), by the row it answers. Refused as
    /// [`Self::declare_subscriber_on_wire`] is, and with [`Refusal::NotBuilt`] by an engine with
    /// no liveliness in this build, which is the provided answer.
    fn declare_liveliness_subscriber_on_wire(
        &self,
        keyexpr: &str,
        wire: WireKey,
        history: bool,
        sink: LivelinessSink,
    ) -> Result<Declared<EntityRow>, Refusal> {
        let _ = (keyexpr, wire, history, sink);
        Err(Refusal::NotBuilt)
    }

    /// Ask a query on `keyexpr` (named on the wire as `wire`) with `opts`: one leg per peer the
    /// engine reaches, and one to the session's own queryables where `opts` admits them.
    /// `callback` is the get's one [`ReplyCallback`], which every leg hands its replies to: the
    /// engine drops it once, when the get is over, which is once its last leg ended and its issue
    /// returned, or within this call for a get that reached nobody or was refused; a get is over
    /// exactly when its callback is dropped. An engine that holds a callback per leg (a query
    /// asked of each face apart) counts its legs itself, as what holds the one. `fan`, when the
    /// get can be cancelled, has the engine attached as what ends the legs it tags with the fan's
    /// key ([`CancellableFan::attach`]), and a fan cancelled while the legs are issued stops the
    /// issuing. The engine reads `fan` only while it holds `callback`, so the caller may keep the
    /// fan where the callback's drop lets it go.
    ///
    /// The number of legs issued, `0` for a get that reached nobody (its destination admits
    /// nobody, or no link is up), which is over at once. A refused get issued no leg and sent
    /// nothing, and answers why: the session is closed; a peer or queryable it
    /// had to ask found no room in the table that holds the session's pending gets
    /// ([`Refusal::TableFull`]; where some found room, the legs that found it are issued); the
    /// query states what this engine does not carry out ([`Refusal::NotHonoured`]: a set of links,
    /// or the one node it is addressed to, which asked of every link would widen it); or the engine
    /// has no requesting end in this build ([`Refusal::NotBuilt`], the provided answer). A get
    /// whose request no link took, where a link was up to send it on, issued no leg either: its
    /// legs were ended at once, and it answers [`Refusal::Unavailable`], or
    /// [`Refusal::ExceedsCapacity`] for a request larger than the session sends.
    fn get_on_wire(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        opts: &QueryOptionsOf<'_>,
        fan: Option<&CancellableFan>,
        callback: ReplyCallback,
    ) -> Result<usize, Refusal> {
        let _ = (keyexpr, wire, opts, fan, callback);
        Err(Refusal::NotBuilt)
    }

    /// [`Self::get_on_wire`] for a query whose VALUE is a buffer of shared memory some owner of a
    /// segment holds, as upstream's `get(..).payload(shm_buf)`: a peer that negotiated shared
    /// memory is sent the buffer's descriptor, any other its bytes, and a queryable of this
    /// session is handed the buffer. The value is `value` under the encoding `opts` name, and not
    /// `opts`' payload. The provided answer asks with the bytes, which is right for an engine with
    /// no shared memory, and is what [`Self::publish_shm_on_wire_all`]'s is for a publication.
    #[cfg(feature = "transport-shm")]
    fn get_shm_on_wire(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        opts: &QueryOptionsOf<'_>,
        value: wz_session_core::extshm::ShmSendHandle,
        fan: Option<&CancellableFan>,
        callback: ReplyCallback,
    ) -> Result<usize, Refusal> {
        let opts = opts.clone().with_payload_lent(value.bytes());
        self.get_on_wire(keyexpr, wire, &opts, fan, callback)
    }

    // The operations below state a set of links (policy `entity-link-restriction`), which each
    // engine decides: the provided answers are those of an engine that does not number its links,
    // which refuses a set by name ([`LinksNotHonoured`]) and makes the call of its no-set twin for
    // no set. An engine that honours a set overrides them. The policy itself is the entry point's
    // to apply, by the session's snapshot (`LinkRestriction::admit_by`), before a set reaches an
    // engine.

    /// [`Self::declare_subscriber_on_wire`] limited to the links of `links`: declared to the nodes
    /// behind those links only. A set the engine cannot honour is refused as that statement
    /// ([`Refusal::NotHonoured`]), and nothing is declared.
    fn declare_subscriber_on_link_set(
        &self,
        keyexpr: &str,
        wire: WireKey,
        allowed_origin: Locality,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        sink: SubscriberSink,
    ) -> Result<Declared<EntityRow>, Refusal> {
        LinksNotHonoured::unless_unrestricted(links)?;
        self.declare_subscriber_on_wire(keyexpr, wire, allowed_origin, retraction, sink)
    }

    /// [`Self::declare_queryable_on_wire`] limited to the links of `reach.links`, as
    /// [`Self::declare_subscriber_on_link_set`] limits a subscriber.
    fn declare_queryable_on_link_set(
        &self,
        keyexpr: &str,
        wire: WireKey,
        complete: bool,
        reach: DeclarationReach,
        retraction: Option<RetractionKey>,
        sink: QueryableSink,
    ) -> Result<Declared<EntityRow>, Refusal> {
        let DeclarationReach {
            allowed_origin,
            links,
        } = reach;
        LinksNotHonoured::unless_unrestricted(links)?;
        self.declare_queryable_on_wire(keyexpr, wire, complete, allowed_origin, retraction, sink)
    }

    /// [`Self::declare_liveliness_token_on_wire`] limited to the links of `links`: announced to
    /// the nodes behind those links only.
    fn declare_liveliness_token_on_link_set(
        &self,
        keyexpr: &str,
        wire: WireKey,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
    ) -> Result<EntityRow, Refusal> {
        LinksNotHonoured::unless_unrestricted(links)?;
        self.declare_liveliness_token_on_wire(keyexpr, wire, retraction)
    }

    /// [`Self::declare_liveliness_subscriber_on_wire`] limited to the links of `links`: its
    /// interest is declared to the nodes behind those links only.
    fn declare_liveliness_subscriber_on_link_set(
        &self,
        keyexpr: &str,
        wire: WireKey,
        history: bool,
        links: LinkRestriction,
        sink: LivelinessSink,
    ) -> Result<Declared<EntityRow>, Refusal> {
        LinksNotHonoured::unless_unrestricted(links)?;
        self.declare_liveliness_subscriber_on_wire(keyexpr, wire, history, sink)
    }

    /// [`Self::liveliness_get_on_wire`] limited to the links of `links`: asked of the nodes behind
    /// those links only. A set the engine cannot honour is refused as that statement
    /// ([`Refusal::NotHonoured`]), no leg is issued and `callback` is dropped.
    fn liveliness_get_on_link_set(
        &self,
        ask: LivelinessGetAsk<'_>,
        links: LinkRestriction,
        fan: Option<&CancellableFan>,
        callback: ReplyCallback,
    ) -> Result<usize, Refusal> {
        LinksNotHonoured::unless_unrestricted(links)?;
        self.liveliness_get_on_wire(ask, fan, callback)
    }
}

/// What holds a session's engine for as long as it is held, and reaches it without holding it
/// ([`Self::Handle`]): a count of an engine of the heap (`Arc`, reached by a `Weak`), or of one an
/// engine places in its session's own memory, reached through a row of a table of the process its
/// own crate keeps. What keeps an engine generic over this keeps either, so an
/// engine that takes no memory of the heap is not made to take it for its holders.
pub trait EngineHolder: Clone + Send + Sync + 'static + Deref<Target: SessionEngine> {
    /// What reaches the engine without keeping it standing.
    type Handle: Clone + Send + Sync;

    /// A reach of the engine `this` holds.
    fn downgrade(this: &Self) -> Self::Handle;

    /// A holder of the engine `handle` reaches, while it can be: `None` once it can no longer.
    fn upgrade(handle: &Self::Handle) -> Option<Self>;

    /// Whether the session of the engine `handle` reaches has been closed, or is gone: what a
    /// reply asks before anything else. A holder whose handle tells it without reaching the
    /// engine answers so; the provided answer reaches it for the length of the question.
    fn handle_closed(handle: &Self::Handle) -> bool {
        Self::upgrade(handle).is_none_or(|engine| SessionEngine::is_closed(&*engine))
    }

    /// Whether the two hold the same engine.
    fn ptr_eq(this: &Self, other: &Self) -> bool;
}

impl<E: SessionEngine + ?Sized> EngineHolder for Arc<E> {
    type Handle = Weak<E>;

    fn downgrade(this: &Self) -> Weak<E> {
        Arc::downgrade(this)
    }

    fn upgrade(handle: &Weak<E>) -> Option<Self> {
        handle.upgrade()
    }

    fn ptr_eq(this: &Self, other: &Self) -> bool {
        Arc::ptr_eq(this, other)
    }
}
