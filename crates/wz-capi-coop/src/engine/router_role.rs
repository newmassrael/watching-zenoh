// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router role on the cooperative engine (`router`): `wz-router-core`'s router over the
//! session's faces, on the host's engine family (`host_router`), owned by the engine.
//!
//! A face is handed to the router as a handle on its row ([`CoopFace`]), and every call the router
//! makes of it lends the link's actions through the face's own send place, as a publish's leg is
//! written: a send waits for the place, a try that finds it held reads as no room, and a face whose
//! place holds no link reads as one whose transport is gone. What the router is handed of a face's
//! records is the read's to give it: a look of a face hands the router the face's link once it
//! is up and takes it back once it is not, and the walk of a face whose link the router holds
//! reads it through the router's read of the face, which routes each record it reads.
//!
//! The session is the router's local face: once the router is made it speaks for the session on
//! every face it holds, and the session tells its faces' peers nothing of its own (its
//! declarations, its replays, its puts, its gets and its gossip). Each subscriber of the session
//! that hears what other nodes publish is a subscriber the router hosts, and what the router hands
//! it is kept until the session's own entry hands it to that subscriber's row with neither the
//! router's tables nor the session's lock held, as a session collects the callbacks a sample
//! reaches under its lock and calls them after it. The session's own put reaches its subscribers
//! as it does without the router, and the router sends it to the faces.
//!
//! A queryable of the session that answers other nodes is a queryable the router hosts, in the
//! same way: what the router hands it is a query it keeps (`FaceRouter::hold_current_query`),
//! copied and handed by the session's own entry to that queryable's row alone, under a generation
//! of its own that no link takes ([`ROUTED_QUERY`]). Its replies go to the router's hold, which
//! routes them to the face that asked, and the router sends the query's Final once the callback
//! has returned and the program let go of every keep of it.

use super::*;
use alloc::sync::Arc;
use core::convert::Infallible;
use core::ptr::NonNull;
use core::time::Duration;

use wz_router_core::face::FaceId as RouterFaceId;
use wz_router_core::face_io::FaceIo;
#[cfg(feature = "gossip")]
use wz_router_core::host_router::{HostDial, HostDialQueue};
use wz_router_core::host_router::{HostRouter, HostSide, HostWake};
use wz_router_core::router_forward::FaceRouter;
use wz_router_core::router_inbound::RouterInbound;
use wz_router_core::tick::RouterClock;
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::encoded_push::SplicedPush;
use wz_session_core::extbound::Bound;
use wz_session_core::extregion::RegionName;
use wz_session_core::face::{EndNames, FaceLinkRow, FaceSnapshot};
use wz_session_core::link::LinkSubject;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::qos::Priority;
use wz_session_core::send_wire_error::SendWireError;
use wz_session_core::session_actions::{Unsent, UnsentShared};
use wz_session_core::tx_deadline::TxExpiry;

use std::collections::VecDeque;
use wz_host_sync::{Mutex, MutexGuard};
use wz_session_core::bounded::PinRoom;
use wz_session_core::row_callback::ListenerKind;
use wz_session_core::sample::Sample;
use wz_session_core::session_tables::{PinnedFanOut, PinnedSubscribers};

use super::pinned::Walk;
use wz_router_core::router_forward::{LocalFaceEvent, MatchPlane};
#[cfg(feature = "queryable")]
use wz_session_core::query_sink::ReplyOut;

/// What this engine names to run the router over the host's family: its sessions' runtime, a send
/// run where it is asked (no thread of the engine's waits for a link's room on the router's
/// behalf), and the bound of a message its sessions rejoin.
pub(super) struct CoopHost<L, C>(Infallible, core::marker::PhantomData<fn() -> (L, C)>);

impl<L: CoopLinks + 'static, C: ClockSource + 'static> HostSide for CoopHost<L, C> {
    type Runtime = LinkRuntime<C, SinkOf<L>>;
    type OffloadRefused = std::io::Error;

    // The ceiling of the message the engine's sessions rejoin from fragments, the one their chains
    // are staged under (none where they grow); a session's own configuration may state less.
    const REASSEMBLY_CHAIN_CAP: usize = wz_runtime_coop::reassembly_rx::SESSION_CHAIN_CAP;

    // A chain of fragments waits for room between its fragments: sent on a thread of its own,
    // so no read of the engine's faces waits behind a slow face, as the tokio engine sends it on
    // a blocking thread. The router keeps one chain at a time for each destination and lane.
    fn offload(send: impl FnOnce() + Send + 'static) -> Result<(), std::io::Error> {
        // In the span the read that moves it off runs in, as the read's own work is.
        let caller = wz_platform::caller_span::CallerSpan::current();
        std::thread::Builder::new()
            .name("wz-router-chain".into())
            .spawn(move || caller.in_scope(send))
            .map(drop)
    }

    // No group of the engine is a face of its router yet (the group faces are T4's, section 2 of
    // docs/design/t5-router-on-coop.md): the handle has no value, so the router holds no group.
    #[cfg(wz_router_multicast_faces)]
    type GroupTx = Infallible;

    #[cfg(wz_router_multicast_faces)]
    fn group_push(tx: &Infallible, _: wz_session_core::owned_send::OwnedSend) -> bool {
        match *tx {}
    }

    // The process's reader, the one a session's shared memory reads through unless the program
    // hands it a storage of its own (`SessionShm::of_process`).
    #[cfg(all(wz_router_transport_shm, feature = "transport-shm"))]
    fn shm_resolver() -> Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync> {
        Arc::new(wz_shm_host::shm_reader::ShmReaderResolver::global())
    }

    #[cfg(all(wz_router_transport_shm, not(feature = "transport-shm")))]
    fn shm_resolver() -> Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync> {
        Arc::new(NoSharedMemory)
    }
}

/// The reader of a build whose sessions offer no shared memory (this crate's `transport-shm`
/// off): no face of it negotiates any, so a descriptor its router is handed names no segment this
/// node reads, and holds none.
#[cfg(all(wz_router_transport_shm, not(feature = "transport-shm")))]
struct NoSharedMemory;

#[cfg(all(wz_router_transport_shm, not(feature = "transport-shm")))]
impl wz_session_core::extshm::ShmResolver for NoSharedMemory {
    fn resolve(&self, _: &wz_session_core::extshm::ShmDescriptor) -> Option<Vec<u8>> {
        None
    }
}

/// The router's clock: the session's `clock` itself, so that the router's deadlines, the ages of
/// what it holds and its interceptors' rates run on the clock a program may move.
fn router_clock<C: ClockSource + Clone>(clock: C) -> RouterClock {
    Arc::new(move || clock.now_us())
}

/// The router of a session over `L`, its faces handles on the session's rows.
pub(super) type CoopRouter<L, C, Abi> = FaceRouter<CoopFace<L, C, Abi>, HostRouter<CoopHost<L, C>>>;

/// The router the engine owns, with what drives it beside the faces' reads: the router's own
/// wake, the turn it is owed, and when its next tick is due. Its tick and its offer of what it
/// holds for links with no room run where the read serves the session's own entry, as the tokio
/// engine's face loop runs them on its timer and its wake.
pub(super) struct RouterRole<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
{
    /// Shared, as a query the router hands a hosted queryable is kept through it
    /// (`FaceRouter::hold_current_query`).
    router: Arc<CoopRouter<L, C, Abi>>,
    /// The router's wake (`RouterInbound::wake_signal`), which it rings when it holds a message
    /// for a link with no room, when a link it watches has room and when a chain it sent off the
    /// read is gone; each ring also owes the router a turn (`RouterOwed`).
    loop_wake: Arc<HostWake>,
    owed: Arc<RouterOwed>,
    /// The router's tick period (`RouterInbound::tick_period`), in microseconds; when the next
    /// tick is due is the session's (`EngineHalf::router_tick_us`), a due of its own entry.
    period_us: u64,
    /// How many of the session's faces the router does not read now (`DirectFace::gated`).
    gated: std::sync::atomic::AtomicUsize,
    /// The session as the router's local face: the subscribers it hosts for the session and what
    /// it handed them.
    local: Arc<LocalFace>,
    /// What the router answered for the keys the session's write filters count, which the
    /// filters and their matching listeners read in its stead (`registry::Peers::declares`).
    matches: Arc<RoutedMatches>,
    /// Where the session's ports are reached, as the router's link-state last named them
    /// (`Session::advertise_ports`).
    advertised: Mutex<Vec<String>>,
    /// The nodes the router names to dial, each of which rings the router's wake
    /// (`FaceRouter::enable_autoconnect_into`): `None` for a router that dials none it is told
    /// of.
    #[cfg(feature = "gossip")]
    dials: Option<Mutex<std::sync::mpsc::Receiver<HostDial>>>,
}

/// The session as the router's local face (`Session::host_in_router`): what the router's
/// hosted subscribers and queryables were handed, kept for the session's own entry to hand out
/// with nothing held (`Session::hand_routed`), since the router calls them under its tables'
/// guard.
#[derive(Default)]
struct LocalFace {
    /// Each sample the router handed a subscriber it hosts for the session, with that
    /// subscriber's row, oldest first.
    owed: Mutex<VecDeque<(DeclaredRow, Sample)>>,
    /// The entities the router hosts for the session: each row's word (`DeclaredRow::to_bits`),
    /// with what the router hosts it as.
    hosted: Mutex<Vec<(u64, Hosted)>>,
    /// Each query the router handed a queryable it hosts for the session, oldest first.
    #[cfg(feature = "queryable")]
    queries: Mutex<VecDeque<RoutedQuery>>,
    /// The queries handed to a queryable's callback that a callback runs on or the program keeps.
    #[cfg(feature = "queryable")]
    answering: Mutex<Vec<RoutedAnswer>>,
    /// The request id the next query the router hands is answered under.
    #[cfg(feature = "queryable")]
    next_rid: core::sync::atomic::AtomicU32,
    /// What the router told the session of its gets (their replies and their ends) and of the
    /// tokens of other nodes, oldest first.
    #[cfg(any(feature = "query", feature = "liveliness"))]
    told: Mutex<VecDeque<LocalFaceEvent>>,
    /// What the session's liveliness subscribers and liveliness gets know of the tokens the router
    /// told it.
    #[cfg(feature = "liveliness")]
    tokens: Mutex<RoutedTokens>,
    /// The id the next interest the session asks the router for tokens under takes: one numbering
    /// for its liveliness subscribers and its liveliness gets, apart from the entities' ids.
    #[cfg(feature = "liveliness")]
    next_interest: core::sync::atomic::AtomicU64,
    /// How a reply the router routed to the session is read, as a face's are.
    #[cfg(feature = "query")]
    replies: Mutex<wz_session_core::reply::ReplyReceive>,
}

impl LocalFace {
    fn owed(&self) -> MutexGuard<'_, VecDeque<(DeclaredRow, Sample)>> {
        self.owed.lock()
    }

    fn hosted(&self) -> MutexGuard<'_, Vec<(u64, Hosted)>> {
        self.hosted.lock()
    }

    #[cfg(feature = "queryable")]
    fn queries(&self) -> MutexGuard<'_, VecDeque<RoutedQuery>> {
        self.queries.lock()
    }

    #[cfg(feature = "queryable")]
    fn answering(&self) -> MutexGuard<'_, Vec<RoutedAnswer>> {
        self.answering.lock()
    }

    #[cfg(any(feature = "query", feature = "liveliness"))]
    fn told(&self) -> MutexGuard<'_, VecDeque<LocalFaceEvent>> {
        self.told.lock()
    }

    #[cfg(feature = "liveliness")]
    fn tokens(&self) -> MutexGuard<'_, RoutedTokens> {
        self.tokens.lock()
    }

    /// The id of an interest the session asks the router for tokens under: never zero.
    #[cfg(feature = "liveliness")]
    fn interest(&self) -> u64 {
        self.next_interest
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1)
    }

    #[cfg(feature = "query")]
    fn replies(&self) -> MutexGuard<'_, wz_session_core::reply::ReplyReceive> {
        self.replies.lock()
    }
}

/// What the router hosts an entity of the session as, by the id it hosts it under.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hosted {
    Subscriber(EntityId),
    #[cfg(feature = "queryable")]
    Queryable(EntityId),
    /// A token of the session, by the entity id it was declared under, which the router holds it
    /// under too.
    #[cfg(feature = "liveliness")]
    Token(EntityId),
    /// A liveliness subscriber of the session, by the interest it asked the router under.
    #[cfg(feature = "liveliness")]
    Liveliness(u64),
}

/// What an entity of the session is hosted as by the router (`Session::host_in_router`).
pub(super) enum HostAs {
    Subscriber,
    /// A queryable, answering for the whole of its key when `complete`.
    #[cfg(feature = "queryable")]
    Queryable {
        complete: bool,
    },
    /// A token of the session, which the router holds as its own.
    #[cfg(feature = "liveliness")]
    Token,
    /// A liveliness subscriber, told the tokens alive as it asks when `history`, but for the keys
    /// `heard` names, which it was told before the router was made.
    #[cfg(feature = "liveliness")]
    Liveliness {
        history: bool,
        heard: std::collections::HashMap<String, u64>,
    },
}

/// Each key the session's faces told the liveliness subscriber `id` alive, by the id of the first
/// token it was told under on it, read as its history reads them (`registry::next_history_token`):
/// what it heard before the router was made.
#[cfg(feature = "liveliness")]
fn heard_before<Abi: EngineCallbacks>(
    app: &registry::App<Abi>,
    faces: &dyn registry::FaceSets,
    id: u64,
) -> std::collections::HashMap<String, u64> {
    let mut heard = std::collections::HashMap::new();
    let mut cursor = HistoryCursor::default();
    while let Some((next, _, token, key)) = registry::next_history_token(app, faces, id, cursor) {
        heard.entry(key.to_owned()).or_insert(token);
        cursor = next;
    }
    heard
}

/// What the session knows of the tokens of other nodes the router told it
/// (`LocalFaceEvent::TokenUp` and `LocalFaceEvent::TokenDown`), for its liveliness subscribers and
/// liveliness gets, as the tokio router node's local face counts them (`router_node::local_face`):
/// a subscriber is told a key when the first token it counts on it comes alive and when the last
/// goes, under the id it was told the key under, as a session's table of remote tokens tells it.
#[cfg(feature = "liveliness")]
#[derive(Default)]
struct RoutedTokens {
    /// The key of each token the router told, by the id it numbers it: the key a retraction by
    /// id is about.
    remote: std::collections::HashMap<u64, String>,
    subscribers: Vec<RoutedLiveliness>,
    /// The liveliness gets a router above this one has not ended, by the interest they asked under.
    #[cfg(feature = "liveliness-get")]
    gets: Vec<RoutedTokensGet>,
}

/// A liveliness subscriber of the session, as the router's tokens reach it.
#[cfg(feature = "liveliness")]
struct RoutedLiveliness {
    /// The interest it asked the router under.
    interest: u64,
    row: DeclaredRow,
    pattern: String,
    history: bool,
    /// Each key it counts alive: the id it was told the key under, and the tokens it counts on it.
    alive: std::collections::HashMap<String, (u64, std::collections::HashSet<u64>)>,
    /// Each key it was told alive before the router was made, by the id it was told it under: the
    /// router's first token on such a key is counted and not told again.
    heard: std::collections::HashMap<String, u64>,
}

/// A sample owed a liveliness subscriber's row: its kind, its key and the id it is told under.
#[cfg(feature = "liveliness")]
type TokenSample = (DeclaredRow, LivelinessSampleKind, String, u64);

#[cfg(feature = "liveliness")]
impl RoutedLiveliness {
    /// `token` is alive on `key`, which the subscriber meets: counted, and told when it is the
    /// first the subscriber counts on the key and `tell` is set.
    fn learn(&mut self, token: u64, key: &str, tell: bool, owed: &mut Vec<TokenSample>) {
        let heard = self.heard.remove(key);
        let held = self
            .alive
            .entry(key.to_owned())
            .or_insert_with(|| (heard.unwrap_or(token), std::collections::HashSet::new()));
        let first = held.1.is_empty();
        if held.1.insert(token) && first && tell && heard.is_none() {
            owed.push((self.row, LivelinessSampleKind::Put, key.to_owned(), held.0));
        }
    }

    /// `gone` are no longer alive on `key`: told the key is gone when it counts no token on it
    /// any more, under the id it was told it under, and under `fallback` when it was never told
    /// it, as upstream's retraction of a token a session was never told reaches it.
    fn forget(&mut self, gone: &[u64], key: &str, fallback: u64, owed: &mut Vec<TokenSample>) {
        let told = match self.alive.get_mut(key) {
            Some(held) => {
                for token in gone {
                    held.1.remove(token);
                }
                if !held.1.is_empty() {
                    return;
                }
                let told = held.0;
                self.alive.remove(key);
                told
            }
            None => self.heard.remove(key).unwrap_or(fallback),
        };
        owed.push((self.row, LivelinessSampleKind::Delete, key.to_owned(), told));
    }
}

#[cfg(feature = "liveliness")]
impl RoutedTokens {
    /// The router told token `id` alive on `key`: pushed to every subscriber that meets the key,
    /// or, as the answer to the interest `interest`, to that subscriber alone, told only if it
    /// asked for history. The first announcement of an id wins.
    fn up(&mut self, id: u64, key: String, interest: Option<u64>, owed: &mut Vec<TokenSample>) {
        if *self.remote.entry(id).or_insert_with(|| key.clone()) != key {
            return;
        }
        for sub in &mut self.subscribers {
            if !wz_session_core::keyexpr_match::keyexpr_intersects(&sub.pattern, &key) {
                continue;
            }
            match interest {
                None => sub.learn(id, &key, true, owed),
                Some(asked) if asked == sub.interest => {
                    let history = sub.history;
                    sub.learn(id, &key, history, owed);
                }
                Some(_) => {}
            }
        }
    }

    /// The router told token `id` gone, or, naming `key` and no id it numbered, every token of
    /// the other nodes on that key.
    fn down(&mut self, id: u64, key: Option<String>, owed: &mut Vec<TokenSample>) {
        let (gone, key) = match (self.remote.remove(&id), key) {
            (Some(held), _) => (vec![id], held),
            (None, Some(key)) => {
                let gone: Vec<u64> = self
                    .remote
                    .iter()
                    .filter(|(_, held)| **held == key)
                    .map(|(id, _)| *id)
                    .collect();
                for id in &gone {
                    self.remote.remove(id);
                }
                (gone, key)
            }
            (None, None) => return,
        };
        for sub in &mut self.subscribers {
            if wz_session_core::keyexpr_match::keyexpr_intersects(&sub.pattern, &key) {
                sub.forget(&gone, &key, id, owed);
            }
        }
    }
}

/// A liveliness get of the session the router asks a router above it for: the keys it was handed.
#[cfg(feature = "liveliness-get")]
struct RoutedTokensGet {
    interest: u64,
    get: wz_session_core::session_tables::PendingGetHandle,
    told: Vec<String>,
}

/// The generation a query the router hands a hosted queryable is answered under: a value of the
/// link generations' counter it reaches past no count of links a session makes, read whole by
/// every answer that names it, so none of a link's queries is taken for one of these.
#[cfg(feature = "queryable")]
pub(super) const ROUTED_QUERY: u64 = u64::MAX;

/// The router's hold of a query it handed a hosted queryable, as what answers it: each call writes
/// one reply into a responder built as the router's handler's was, and the last drop of it lets
/// the router send the query's Final.
#[cfg(feature = "queryable")]
type RoutedReply = Arc<dyn Fn(&mut dyn FnMut(&mut dyn ReplyOut)) + Send + Sync>;

/// A query the router handed a queryable it hosts for the session, copied out of the router's
/// call for the session's own entry to hand to the queryable's row (`Session::hand_routed`).
#[cfg(feature = "queryable")]
struct RoutedQuery {
    row: DeclaredRow,
    rid: wz_session_core::wire_id::RequestId,
    keyexpr: String,
    parameters: Option<Vec<u8>>,
    /// The value: the buffer the router lent where it went through shared memory, which the
    /// queryable is handed as such (`QueryRef::payload_shared`), and a copy of the bytes the
    /// query carried otherwise.
    payload: Option<wz_session_core::link::RxBytes>,
    /// Whether `payload` is the buffer the router lent.
    payload_lent: bool,
    encoding: Option<(u32, Option<Vec<u8>>)>,
    attachment: Option<Vec<u8>>,
    source_info: Option<wz_session_core::sample::SourceInfo>,
    qos: wz_session_core::sample::QosLevel,
    requester: Option<[u8; 16]>,
    reply: RoutedReply,
}

#[cfg(feature = "queryable")]
impl RoutedQuery {
    /// `query`, as the router handed it to the queryable of `row`, answered under `rid` through
    /// `reply`.
    fn of(
        row: DeclaredRow,
        rid: wz_session_core::wire_id::RequestId,
        query: &QueryRef<'_>,
        reply: RoutedReply,
    ) -> Self {
        // Kept as the router lent it, a reference of its own, so the queryable reads the buffer
        // and not a copy, as a link's query in shared memory is handed.
        let (payload, payload_lent) = match query.payload_shared {
            Some(lent) => (Some(lent.clone()), true),
            None => (
                query
                    .payload
                    .map(|bytes| wz_session_core::link::RxBytes::from(bytes.to_vec())),
                false,
            ),
        };
        Self {
            row,
            rid,
            keyexpr: query.keyexpr.to_owned(),
            parameters: query.parameters.map(<[u8]>::to_vec),
            payload,
            payload_lent,
            encoding: query
                .encoding
                .map(|(id, schema)| (id, schema.map(<[u8]>::to_vec))),
            attachment: query.attachment.map(<[u8]>::to_vec),
            source_info: query.source_info.cloned(),
            qos: query.qos,
            requester: query.requester,
            reply,
        }
    }

    /// The query as the queryable is shown it.
    fn record(&self) -> QueryRef<'_> {
        QueryRef {
            parameters: self.parameters.as_deref(),
            payload: self
                .payload
                .as_ref()
                .map(wz_session_core::link::RxBytes::as_slice),
            payload_shared: self.payload.as_ref().filter(|_| self.payload_lent),
            encoding: self
                .encoding
                .as_ref()
                .map(|(id, schema)| (*id, schema.as_deref())),
            attachment: self.attachment.as_deref(),
            source_info: self.source_info.as_ref(),
            requester: self.requester,
            ..QueryRef::new(self.rid, &self.keyexpr, self.qos)
        }
    }
}

/// A query the router handed that a queryable's callback runs on or the program keeps: how many
/// of the two hold it, and how many of those are keeps. The last let go of drops the router's
/// hold, which sends the query's Final.
#[cfg(feature = "queryable")]
struct RoutedAnswer {
    rid: wz_session_core::wire_id::RequestId,
    reply: RoutedReply,
    holds: u32,
    kept: u32,
}

/// What a ring of the router's wake leaves for the read, from whichever thread rang it: the turn
/// owed, and the session's reader woken to take it. The reader's waker names the session's wait
/// by its handles, which the session closes as it drops, so the role lets go of it before.
struct RouterOwed {
    woken: AtomicBool,
    reader: Mutex<Option<core::task::Waker>>,
}

/// What the router declares of the other nodes for each key a write filter of the session counts,
/// as the router last answered (`FaceRouter::matching`): what the filters and their matching
/// listeners read once the router speaks for the session, since the faces' peers declare to the
/// router and not to the session. Read under the session's lock, it is answered outside it, where
/// the session's own entry is served (`Session::match_in_router`), as the router's tables are
/// never taken under the session's lock; a key it holds no answer for reads as declared by none
/// until that answer is in.
pub(super) struct RoutedMatches {
    /// Each answer by the plane, the key and the one node a filter is addressed to (`None` for
    /// the other nodes together, `FaceRouter::matching`; a node's for that node alone,
    /// `FaceRouter::matching_to`).
    answers: Mutex<Vec<RoutedAnswerOf>>,
    /// Whether the answers are owed again: the router wrote its tables since they were taken
    /// (`LocalFaceEvent::Changed`), or a filter asked a key they hold no answer for.
    owed: AtomicBool,
    rouse: Arc<RouterOwed>,
}

impl RoutedMatches {
    /// Whether the router answered that a node other than this one declared what `plane` counts
    /// on `key`: `false`, and the answer owed, for a key the router was not asked yet.
    pub(super) fn declares(&self, plane: Plane, key: &str) -> bool {
        self.answered(plane, key, None)
    }

    /// Whether the router answered that the one node `node` names declared what `plane` counts
    /// on `key` (`FaceRouter::matching_to`), as [`Self::declares`] reads the other nodes: `false`,
    /// and the answer owed, for a key and a node the router was not asked yet.
    #[cfg(feature = "publish-target")]
    pub(super) fn declares_at(&self, plane: Plane, key: &str, node: &[u8]) -> bool {
        self.answered(plane, key, Some(node))
    }

    fn answered(&self, plane: Plane, key: &str, node: Option<&[u8]>) -> bool {
        let answered = self
            .answers
            .lock()
            .iter()
            .find(|(of, at, to, _)| {
                *of == plane && at == key && to.as_ref().map(SessionZid::as_slice) == node
            })
            .map(|(_, _, _, declared)| *declared);
        answered.unwrap_or_else(|| {
            self.owe();
            false
        })
    }

    fn owe(&self) {
        self.owed.store(true, Ordering::Release);
        self.rouse.rouse();
    }

    /// Keep `answers` in place of the last: whether any answer moved.
    fn answer(&self, answers: Vec<RoutedAnswerOf>) -> bool {
        let mut held = self.answers.lock();
        let moved = *held != answers;
        *held = answers;
        moved
    }
}

/// One answer of the router's that [`RoutedMatches`] keeps: the plane, the key, the one node it
/// was asked of (`None` for the other nodes together) and whether it declared a match.
type RoutedAnswerOf = (Plane, String, Option<SessionZid>, bool);

/// What the router counts for a write filter of `plane`.
fn match_plane(plane: Plane) -> MatchPlane {
    match plane {
        Plane::Subscribers => MatchPlane::Subscribers,
        Plane::Queryables { complete_required } => MatchPlane::Queryables { complete_required },
    }
}

impl RouterOwed {
    fn rouse(&self) {
        self.woken.store(true, Ordering::Release);
        let reader = self.reader.lock();
        if let Some(reader) = reader.as_ref() {
            reader.wake_by_ref();
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> RouterRole<L, C, Abi> {
    /// The role of `router`, whose wake owes it a turn and wakes the session's reader through
    /// `reader` (`Session::reader_wake`), `None` where the session's stack gives no wake: its
    /// reads then find the turn at their next pass.
    fn new(router: CoopRouter<L, C, Abi>, reader: Option<core::task::Waker>) -> Self {
        let router = Arc::new(router);
        let loop_wake = RouterInbound::wake_signal(&*router);
        let owed = Arc::new(RouterOwed {
            woken: AtomicBool::new(false),
            reader: Mutex::new(reader),
        });
        let rouse = Arc::clone(&owed);
        // The wake is the router's, made with it, and told by nothing else.
        let told = loop_wake.tell_also(move || rouse.rouse());
        debug_assert!(told, "a router's wake is told by its role alone");
        let period_us =
            u64::try_from(RouterInbound::tick_period(&*router).as_micros()).unwrap_or(u64::MAX);
        let local = Arc::new(LocalFace::default());
        let matches = Arc::new(RoutedMatches {
            answers: Mutex::new(Vec::new()),
            owed: AtomicBool::new(false),
            rouse: Arc::clone(&owed),
        });
        // Watched before the first answer is taken, so no write of the tables is missed between.
        router.watch_matching();
        // What the router tells the session of its gets is kept for the session's own entry, as
        // what it hands a hosted subscriber is, and a write of its tables owes the filters'
        // answers again; the rest it tells its local face is not this role's to read.
        let (told, changed) = (Arc::clone(&local), Arc::clone(&matches));
        router.attach_local_face(Arc::new(move |event: LocalFaceEvent| match event {
            LocalFaceEvent::Changed => changed.owe(),
            #[cfg(feature = "query")]
            LocalFaceEvent::Reply(_)
            | LocalFaceEvent::ReplyRead { .. }
            | LocalFaceEvent::ReplyFinal { .. } => {
                told.told().push_back(event);
                changed.rouse.rouse();
            }
            #[cfg(feature = "liveliness")]
            LocalFaceEvent::TokenUp { .. }
            | LocalFaceEvent::TokenDown { .. }
            | LocalFaceEvent::InterestFinal { .. } => {
                told.told().push_back(event);
                changed.rouse.rouse();
            }
            #[cfg(not(feature = "query"))]
            LocalFaceEvent::Reply(_)
            | LocalFaceEvent::ReplyRead { .. }
            | LocalFaceEvent::ReplyFinal { .. } => {}
            #[cfg(not(feature = "liveliness"))]
            LocalFaceEvent::TokenUp { .. }
            | LocalFaceEvent::TokenDown { .. }
            | LocalFaceEvent::InterestFinal { .. } => {}
        }));
        #[cfg(not(any(feature = "query", feature = "liveliness")))]
        let _ = told;
        Self {
            router,
            loop_wake,
            owed,
            period_us,
            gated: std::sync::atomic::AtomicUsize::new(0),
            local,
            matches,
            advertised: Mutex::new(Vec::new()),
            #[cfg(feature = "gossip")]
            dials: None,
        }
    }

    /// Have the router dial each node its link-state names that `policy` admits and no face of
    /// it reaches, as the tokio engine's node has its forwarder: each named node is queued for
    /// the session's turn (`Session::dial_router_named`), which the router's wake owes.
    #[cfg(feature = "gossip")]
    fn autoconnect(&mut self, policy: wz_routing_graph::AutoConnect) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.router.enable_autoconnect_into(
            policy,
            HostDialQueue::waking(tx, Arc::clone(&self.loop_wake)),
        );
        self.dials = Some(Mutex::new(rx));
    }
}

// A ring after the role is gone (a chain's send that outlived the engine) owes a turn no read
// takes and wakes no reader: the session's wait, whose handles the waker names, closes after the
// role, which is declared before it.
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Drop
    for RouterRole<L, C, Abi>
{
    fn drop(&mut self) {
        *self.owed.reader.lock() = None;
        // A query the router handed and the session did not hand out, or one a program still
        // keeps, holds the router: let go of here, they would hold it for good through the
        // handlers the router keeps of the local face.
        #[cfg(feature = "queryable")]
        {
            let queries = core::mem::take(&mut *self.local.queries());
            let answering = core::mem::take(&mut *self.local.answering());
            drop((queries, answering));
        }
    }
}

/// What the router is owed at a turn of the session's own entry (`Session::router_turn`).
#[derive(Clone, Copy, Default)]
pub(super) struct RouterTurn {
    /// Its wake rang: what it holds for links with no room is offered again.
    woken: bool,
    /// Its tick is due.
    ticks: bool,
}

/// A face of the session as the router holds it: a handle on the face's row, which reaches the
/// face's link through the row's send place.
pub(super) struct CoopFace<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    NonNull<direct::DirectFace<L, C, Abi>>,
);

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> CoopFace<L, C, Abi> {
    /// The handle on `face`. Only the engine's router holds one (`Session::route_faces`): the
    /// engine declares the router before its rows, so every handle is dropped before the row it
    /// points to, and a row stays where it lies for the engine's life.
    fn of(face: &direct::DirectFace<L, C, Abi>) -> Self {
        shared_among_threads(face);
        Self(NonNull::from(face))
    }

    fn face(&self) -> &direct::DirectFace<L, C, Abi> {
        // SAFETY: the row outlives the handle where it lay when the handle was made (`Self::of`).
        unsafe { self.0.as_ref() }
    }

    /// `f` on the actions of the face's link, the place waited for; `None` while it holds none.
    fn read<U: Send>(&self, f: impl FnOnce(&LinkHandle<C, SinkOf<L>>) -> U + Send) -> Option<U> {
        self.face().lend_actions(f)
    }
}

/// The router's notice of a face's room (`FaceIo::watch_link_room`) in the form a face's place
/// keeps a waker in (`FaceSite::watch_room`).
struct RoomWake(Arc<dyn Fn() + Send + Sync>);

impl std::task::Wake for RoomWake {
    fn wake(self: Arc<Self>) {
        (self.0)();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        (self.0)();
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Clone
    for CoopFace<L, C, Abi>
{
    fn clone(&self) -> Self {
        Self(self.0)
    }
}

/// What a handle is made of: a row that threads share (`CoopFace::of`), which the handle's `Send`
/// and `Sync` stand on.
fn shared_among_threads<T: Sync>(_: &T) {}

// SAFETY: a handle is a shared reference to its row in all but its lifetime, which the engine's
// field order bounds (`CoopFace::of`), and the row is `Sync` (`shared_among_threads`).
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Send
    for CoopFace<L, C, Abi>
{
}

// SAFETY: as for `Send`.
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Sync
    for CoopFace<L, C, Abi>
{
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> FaceIo
    for CoopFace<L, C, Abi>
{
    fn peer_zid(&self) -> Option<Vec<u8>> {
        self.read(|actions| actions.peer_zid()).flatten()
    }

    fn peer_whatami_wire(&self) -> Option<u8> {
        self.read(|actions| actions.peer_whatami_wire()).flatten()
    }

    fn verified_peer_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        self.read(|actions| actions.verified_peer_zid()).flatten()
    }

    fn peer_remote_bound(&self) -> Option<Bound> {
        self.read(|actions| actions.peer_remote_bound()).flatten()
    }

    fn peer_region(&self) -> Option<RegionName> {
        self.read(|actions| actions.peer_region()).flatten()
    }

    // The subject is copied out of the lend, which hands out nothing it does not own.
    fn with_link_subject<X>(&self, read: impl FnOnce(Option<&LinkSubject>) -> X) -> X {
        let subject = self
            .read(|actions| actions.with_link_subject(|subject| subject.cloned()))
            .flatten();
        read(subject.as_ref())
    }

    fn acl_username(&self) -> Option<String> {
        self.read(|actions| actions.peer_acl_username()).flatten()
    }

    fn face_snapshot(&self) -> Option<FaceSnapshot> {
        self.read(|actions| FaceSnapshot::of_actions(&**actions))
            .flatten()
    }

    fn face_link_row_at(
        &self,
        at: usize,
        names: &mut EndNames,
    ) -> Option<Result<FaceLinkRow, usize>> {
        self.read(|actions| FaceLinkRow::at_of_actions(&**actions, at, names))
            .flatten()
    }

    fn send_network_message_qos(
        &self,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), SendWireError> {
        self.read(|actions| actions.send_network_message_qos(msg, reliable, express, priority))
            .unwrap_or(Err(SendWireError::TransportUnavailable))
    }

    fn try_send_network_message_qos(
        &self,
        msg: &NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), Unsent> {
        match self.face().try_lend_actions(|actions| {
            actions.try_send_network_message_qos(msg, reliable, express, priority)
        }) {
            Lend::Lent(sent) => sent,
            Lend::Held => {
                self.face().ask_room();
                Err(Unsent::NoRoom)
            }
            Lend::Empty => Err(Unsent::Failed(SendWireError::TransportUnavailable)),
        }
    }

    fn try_send_encoded_push_qos(
        &self,
        push: SplicedPush<'_>,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), UnsentShared> {
        match self.face().try_lend_actions(|actions| {
            actions.try_send_encoded_push_qos(push, reliable, express, priority)
        }) {
            Lend::Lent(sent) => sent,
            Lend::Held => {
                self.face().ask_room();
                Err(UnsentShared::NoRoom)
            }
            Lend::Empty => Err(UnsentShared::Failed(SendWireError::TransportUnavailable)),
        }
    }

    // The face's room is its place's: a link of this engine has no queue that tells room of its
    // own, and a lend to reach the link's would wait for the holder the watch is for.
    fn watch_link_room(&self, waker: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.face()
            .watch_room(waker.map(|wake| core::task::Waker::from(Arc::new(RoomWake(wake)))));
    }

    fn wait_before_close(&self) -> Duration {
        self.read(|actions| actions.wait_before_close())
            .unwrap_or(Duration::ZERO)
    }

    // A face whose link is gone has no session left to close.
    fn settle_blocking_expiry(&self) -> TxExpiry {
        self.read(|actions| actions.settle_blocking_expiry())
            .unwrap_or(TxExpiry::Kept)
    }

    fn link_writer_only(&self) {
        let _ = self.read(|actions| actions.link_writer_only());
    }

    fn stop_keepalives(&self) {
        let _ = self.read(|actions| actions.stop_keepalives());
    }

    fn close_for_capacity(&self) {
        let _ = self.read(|actions| actions.close_for_capacity());
    }

    fn close_for_replacement(&self) {
        let _ = self.read(|actions| actions.close_for_replacement());
    }

    fn release_link_admission(&self) {
        let _ = self.read(|actions| actions.release_link_admission());
    }

    #[cfg(wz_router_transport_stats)]
    fn with_transport_stats(
        &self,
        charge: impl FnOnce(&wz_session_core::stats::TransportStats) + Send,
    ) {
        let _ = self.read(|actions| charge(&actions.tx.stats));
    }

    // A face whose link went is read as what the link counted, kept as the look that lost it let
    // go of it (`DirectFace::keep_reading`): the router retires the face after that look.
    #[cfg(wz_router_resource_snapshot)]
    fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.face().kept_reading().unwrap_or_else(|| {
            self.read(|actions| actions.message_reading())
                .unwrap_or_default()
        })
    }

    // The link's key ids, installed as it was made (`LinkMaking::tell_made`), before the router
    // holds its face.
    #[cfg(wz_router_shared_key_ids)]
    fn link_keys(&self) -> Option<wz_session_core::shared_key_ids::LinkKeys> {
        self.read(|actions| actions.link_keys())
    }

    #[cfg(wz_router_transport_shm)]
    fn is_shm(&self) -> bool {
        self.read(|actions| actions.is_shm()).unwrap_or(false)
    }

    #[cfg(wz_router_transport_shm)]
    fn shm_admits(&self, protocol: u32) -> bool {
        self.read(|actions| actions.shm_admits(protocol))
            .unwrap_or(false)
    }

    #[cfg(wz_router_transport_shm)]
    fn send_network_message_relayed(
        &self,
        msg: NetworkMessage,
        reliable: bool,
        express: bool,
        priority: Priority,
        holds: &dyn wz_session_core::extshm::ShmRelayHolds,
    ) -> Result<bool, SendWireError> {
        self.read(|actions| {
            actions.send_network_message_relayed(msg, reliable, express, priority, holds)
        })
        .unwrap_or(Err(SendWireError::TransportUnavailable))
    }

    #[cfg(wz_router_session_extshm)]
    fn acknowledge_shm_slice(&self, band: usize) {
        let _ = self.read(|actions| actions.acknowledge_shm_slice(band));
    }

    // The handle is the target: each of its calls lends the session as every other call does.
    #[cfg(wz_router_close_ingress)]
    fn session_target(&self) -> &dyn wz_session_core::lifecycle_query::SessionTarget {
        self
    }

    #[cfg(wz_router_adminspace)]
    fn admin_session(
        &self,
        peer_zid_hex: String,
        whatami: Option<String>,
        weight: Option<wz_router_core::face_io::AdminLinkWeight>,
    ) -> wz_router_core::face_io::AdminSession {
        use wz_router_core::face_io::{AdminSession, SessionAdminRow};
        let mut filed = Some((peer_zid_hex, whatami, weight));
        let row = self
            .read(|actions| {
                let (peer_zid_hex, whatami, weight) = filed.take()?;
                Some(SessionAdminRow::admin_session(
                    &**actions,
                    peer_zid_hex,
                    whatami,
                    weight,
                ))
            })
            .flatten();
        // A face whose link is gone is filed under what the router knows of it, with no link.
        row.unwrap_or_else(|| {
            let (peer_zid_hex, whatami, weight) = filed.take().unwrap_or_default();
            AdminSession {
                peer_zid_hex,
                whatami,
                weight,
                ..AdminSession::default()
            }
        })
    }
}

/// The face as the lifecycle close query reads and orders it, through the session its link holds:
/// a face whose link is gone names no peer, so the query passes over it.
#[cfg(wz_router_close_ingress)]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    wz_session_core::lifecycle_query::SessionTarget for CoopFace<L, C, Abi>
{
    fn peer_zid(&self) -> Option<Vec<u8>> {
        FaceIo::peer_zid(self)
    }

    fn close_ordered(&self) -> bool {
        self.read(|actions| {
            wz_session_core::lifecycle_query::SessionTarget::close_ordered(&**actions)
        })
        .unwrap_or(true)
    }

    fn order_close(&self) {
        let _ = self.read(|actions| {
            wz_session_core::lifecycle_query::SessionTarget::order_close(&**actions)
        });
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Route between the session's faces: the engine's router, made at the first call as a router
    /// of the session's zid, holds each face whose link is up now, by its row, and each look of a
    /// face from then on hands it the face's link once that comes up and takes it back once it goes
    /// (`Self::hold_in_router`). Answers how many links it holds. Each face's read slot is taken in
    /// turn, waited for while a read holds it, so this is called with nothing of the session held
    /// and never from a callback a read makes.
    pub fn route_faces(&self) -> usize {
        let mut made = false;
        self.router.get_or_init(|| {
            made = true;
            let zid = wz_routing_graph::Zid::from_slice(&wz_capi_port::SessionApi::zid(self));
            // The router's deadlines (a destination's hold, a query's) are the session's: on its
            // clock, which a program may move, and not the wall's.
            let router = match self.live() {
                Some(held) => Self::router_of(&held.0.engine, zid),
                // A session closed before its router is made is never stepped again: its
                // router's clock stands.
                None => CoopRouter::with_clock(zid, Arc::new(|| 0u64)),
            };
            #[cfg(not(feature = "gossip"))]
            let role = RouterRole::new(router, self.reader_wake.clone());
            #[cfg(feature = "gossip")]
            let role = {
                let mut role = RouterRole::new(router, self.reader_wake.clone());
                let policy = self
                    .live()
                    .and_then(|held| Self::autoconnect_of(&held.0.engine, zid));
                if let Some(policy) = policy {
                    role.autoconnect(policy);
                }
                role
            };
            // The first tick is due at once: the session's next turn of its own entry takes it.
            // From here the router speaks for the session on its faces
            // (`EngineHalf::speaks_on_faces`): what a face's replay still owed its peer is not
            // told by the session.
            if let Some(mut held) = self.live() {
                held.0.engine.router_tick_us = 0;
                held.0.engine.routed_matches = Some(Arc::clone(&role.matches));
                held.0.quiet_replays();
            }
            role
        });
        if made {
            self.host_session_entities();
        }
        self.turned().filter(|face| self.route_face(face)).count()
    }

    /// The router of the session `engine` holds, of the zid `zid`, on the session's clock: the
    /// node its config states (`CoopConfig::node`), of the session's role, under its policies
    /// and limits and keeping its south apart as the node states; a router under zenoh's own
    /// values for a session that states none.
    fn router_of(
        engine: &EngineHalf<L, C, Abi>,
        zid: wz_routing_graph::Zid,
    ) -> CoopRouter<L, C, Abi> {
        let clock = router_clock(engine.clock.clone());
        let Some(node) = engine.config.node.as_ref() else {
            return Self::reading_shared_memory(engine, CoopRouter::with_clock(zid, clock));
        };
        let router = CoopRouter::for_node_with_clock(
            engine.config.whatami,
            zid,
            clock,
            node.timestamping,
            &engine.policy,
            &node.runtime_limits,
        )
        .with_drop_future_timestamp(node.drop_future_timestamp)
        .with_limits(&engine.config.limits)
        .with_south_partition(node.south.clone());
        // A node's namespace is its session's face's, which its router decorates; its links
        // carry none (`CoopConfig::link_namespace`), so the keys the router forwards for the
        // other nodes are not moved into it.
        #[cfg(feature = "routing-namespace")]
        let router = match engine.config.namespace.clone() {
            Some(prefix) => router.with_local_namespace(prefix),
            None => router,
        };
        // Whether the graphs the router floods carry the nodes past the next hop
        // (`scouting/gossip/multihop`).
        #[cfg(feature = "gossip")]
        if let Some(gossip) = &engine.config.gossip {
            router.set_gossip_multihop(gossip.multihop);
        }
        // The traffic policy of a node is its router's, both flows, as the tokio engine's node
        // installs it on its forwarder: what a face reads reaches the router and not the
        // session's receive, so the session's ingress rules never see it, and the links give the
        // router's sends no gate of their own (`CoopConfig::link_traffic_policy`).
        #[cfg(feature = "interceptors")]
        if let Some(policy) = &engine.config.traffic_policy {
            router.set_interceptors(policy.clone());
        }
        Self::reading_shared_memory(engine, router)
    }

    /// `router` handing the session's own subscribers and queryables what a face sends in
    /// shared memory as the buffer, read through the session's reader (`SessionShm::reader`),
    /// the one each face of the session reads through, as the tokio engine's node gives its
    /// forwarder its program's reader. A router given none hands them nothing of such a message.
    fn reading_shared_memory(
        engine: &EngineHalf<L, C, Abi>,
        router: CoopRouter<L, C, Abi>,
    ) -> CoopRouter<L, C, Abi> {
        #[cfg(feature = "transport-shm")]
        if let Some(shm) = &engine.config.shared_memory {
            router.set_host_shm_resolver(shm.reader());
        }
        #[cfg(not(feature = "transport-shm"))]
        let _ = engine;
        router
    }

    /// Which of the nodes its router is told of the node `engine`'s session states dials: its
    /// gossip's autoconnect, as the tokio engine's node has its forwarder dial them, the role
    /// matcher deciding (a router's shipped one admits nobody). `None` for a session that states
    /// no node or does not gossip, and for a client, which gossip introduces to nobody.
    #[cfg(feature = "gossip")]
    fn autoconnect_of(
        engine: &EngineHalf<L, C, Abi>,
        zid: wz_routing_graph::Zid,
    ) -> Option<wz_routing_graph::AutoConnect> {
        engine.config.node.as_ref()?;
        if engine.config.whatami == WhatAmI::Client {
            return None;
        }
        let policy = engine.config.gossip.as_ref()?;
        Some(wz_routing_graph::AutoConnect::with_strategies(
            zid,
            policy.autoconnect,
            policy.strategies,
        ))
    }

    /// Have the router host each subscriber the session holds as the router is made
    /// (`Self::host_in_router`): read under one hold of the session's lock, hosted after it.
    fn host_session_entities(&self) {
        let rows: Vec<(DeclaredRow, EntityId, String, Locality, HostAs)> = match self.live() {
            Some(held) => tables(&held.0.app)
                .entity_rows()
                .filter_map(|(handle, row)| {
                    // Named by the table its declaration answered, as its undeclaration names it.
                    let (kind, table) = match row.callback().kind() {
                        // A subscriber on an aggregate is heard through the aggregate's row.
                        #[cfg(feature = "open-plan")]
                        ListenerKind::Samples if row.untold() => return None,
                        ListenerKind::Samples => (HostAs::Subscriber, DeclaredTable::Subscribers),
                        #[cfg(feature = "open-plan")]
                        ListenerKind::Aggregate => (HostAs::Subscriber, DeclaredTable::Aggregates),
                        #[cfg(feature = "queryable")]
                        ListenerKind::Queries => (
                            HostAs::Queryable {
                                complete: row.complete(),
                            },
                            DeclaredTable::Queryables,
                        ),
                        #[cfg(feature = "liveliness")]
                        ListenerKind::Token => (HostAs::Token, DeclaredTable::Tokens),
                        // It asks the router as it was declared, as upstream's subscriber asks the
                        // session it is declared on (`zenoh/src/api/session.rs` @
                        // `let known_tokens = if history {`), and what its faces told it is
                        // not told again (`RoutedLiveliness::heard`).
                        #[cfg(feature = "liveliness")]
                        ListenerKind::Tokens => {
                            let history = row.liveliness().is_some_and(|live| live.history());
                            let heard = row.liveliness().map_or_else(Default::default, |live| {
                                heard_before(&held.0.app, &held.0.faces, u64::from(live.id()))
                            });
                            (
                                HostAs::Liveliness { history, heard },
                                DeclaredTable::LivelinessSubscribers,
                            )
                        }
                        _ => return None,
                    };
                    let declared = DeclaredRow {
                        table,
                        ..DeclaredRow::of(handle)
                    };
                    // A token and a liveliness subscriber take no origin: the router holds each.
                    let origin = match kind {
                        #[cfg(feature = "liveliness")]
                        HostAs::Token | HostAs::Liveliness { .. } => Locality::Any,
                        _ => row.origin(),
                    };
                    Some((
                        declared,
                        row.id(),
                        row.key().as_str().to_owned(),
                        origin,
                        kind,
                    ))
                })
                .collect(),
            None => return,
        };
        for (row, id, keyexpr, origin, kind) in rows {
            self.host_in_router(row, id, &keyexpr, origin, kind);
        }
    }

    /// Have the router host the session's subscriber `row`, declared under `id`, on `keyexpr`,
    /// which takes what `origin` admits: under the same id, as upstream's router holds a session's
    /// declaration under the id its runtime numbered it by
    /// (`zenoh/src/api/session.rs` @ `let id = self.0.runtime.next_id();`). One subscriber of
    /// the router's local face for each of the session's that
    /// hears other nodes, taking what the faces send alone, as the session's own put reaches its
    /// subscribers without the router. What the router hands it is kept, and the session's reader
    /// woken to hand it out (`Self::hand_routed`). Nothing while no router is made, for a
    /// subscriber of the session's own puts alone, and for a row the router hosts already.
    pub(super) fn host_in_router(
        &self,
        row: DeclaredRow,
        id: EntityId,
        keyexpr: &str,
        origin: Locality,
        kind: HostAs,
    ) {
        let Some(role) = self.router.get() else {
            return;
        };
        if !origin.allows_remote() {
            return;
        }
        let word = row.to_bits();
        let mut hosted = role.local.hosted();
        if hosted.iter().any(|(at, _)| *at == word) {
            return;
        }
        let local = Arc::clone(&role.local);
        let owed = Arc::clone(&role.owed);
        let as_hosted = match kind {
            HostAs::Subscriber => {
                let handler = Box::new(move |sample: &SampleRef<'_>| {
                    local.owed().push_back((row, Sample::from_record(sample)));
                    owed.rouse();
                });
                role.router
                    .host_subscriber_from(id, keyexpr, Locality::Remote, handler);
                Hosted::Subscriber(id)
            }
            #[cfg(feature = "queryable")]
            HostAs::Queryable { complete } => {
                // Weak: the router keeps the handler, which would otherwise keep the router.
                let router = Arc::downgrade(&role.router);
                let handler = Box::new(
                    move |query: &QueryRef<'_>, _: &mut dyn ReplyOut, _: EntityId| {
                        let Some(held) = router
                            .upgrade()
                            .and_then(|router| router.hold_current_query())
                        else {
                            return;
                        };
                        let rid = local.next_rid.fetch_add(1, Ordering::Relaxed);
                        let reply: RoutedReply =
                            Arc::new(move |answer: &mut dyn FnMut(&mut dyn ReplyOut)| {
                                held.reply(answer);
                            });
                        local
                            .queries()
                            .push_back(RoutedQuery::of(row, rid, query, reply));
                        owed.rouse();
                    },
                );
                role.router
                    .host_queryable_from(id, keyexpr, complete, Locality::Remote, handler);
                Hosted::Queryable(id)
            }
            #[cfg(feature = "liveliness")]
            HostAs::Token => {
                role.router.host_token(id, keyexpr);
                Hosted::Token(id)
            }
            // Counted before the router is asked, so no answer finds the subscriber missing. The
            // router is asked for the tokens alive now whatever `history` says, so the subscriber
            // knows which keys were alive when it asked: a token declared on one of them later is
            // not a key that comes alive.
            #[cfg(feature = "liveliness")]
            HostAs::Liveliness { history, heard } => {
                let interest = role.local.interest();
                role.local.tokens().subscribers.push(RoutedLiveliness {
                    interest,
                    row,
                    pattern: keyexpr.to_owned(),
                    history,
                    alive: std::collections::HashMap::new(),
                    heard,
                });
                role.router
                    .ask_local_tokens(interest, keyexpr, true, history);
                Hosted::Liveliness(interest)
            }
        };
        hosted.push((word, as_hosted));
    }

    /// Have the router let go of the session's subscriber `row` it hosts
    /// (`Self::host_in_router`). Nothing for a row it does not host.
    pub(super) fn unhost_in_router(&self, row: DeclaredRow) {
        let Some(role) = self.router.get() else {
            return;
        };
        let word = row.to_bits();
        let id = {
            let mut hosted = role.local.hosted();
            let Some(at) = hosted.iter().position(|(at, _)| *at == word) else {
                return;
            };
            hosted.swap_remove(at).1
        };
        match id {
            Hosted::Subscriber(id) => {
                role.router.unhost_subscriber(id);
            }
            #[cfg(feature = "queryable")]
            Hosted::Queryable(id) => {
                role.router.unhost_queryable(id);
            }
            #[cfg(feature = "liveliness")]
            Hosted::Token(id) => {
                role.router.unhost_token(id);
            }
            // The router tells the interest nothing more, and what it told stays bound to the
            // ids it told it under until each token goes, as upstream's broker keeps them.
            #[cfg(feature = "liveliness")]
            Hosted::Liveliness(interest) => {
                role.router.forget_local_tokens(interest);
                role.local
                    .tokens()
                    .subscribers
                    .retain(|sub| sub.interest != interest);
            }
        }
    }

    /// Send the session's own put of `payload` on `keyexpr` by `opts` to the faces, through
    /// the router, which routes it as a put of its local face: to each face whose peer declared
    /// its key. A payload that lies in the buffer of shared memory `shm` is routed as the buffer
    /// (`FaceRouter::publish_shm_with`): each face whose peer reads its protocol is sent its
    /// descriptor, any other its bytes, as the session's own legs send it without the router. The
    /// session's own subscribers are handed it by the session (`Self::publish_to_subscribers`),
    /// so the router is asked for the faces alone. Nothing while no router is made. Refused when
    /// the router cannot build the put or it is past what a face may be sent whole, a bound every
    /// face shares. A put addressed to one node, by its options or by its publisher's row (`node`),
    /// is sent to that node's face alone, where that node declared its key.
    pub(super) fn route_own_put(
        &self,
        keyexpr: &str,
        payload: &[u8],
        shm: InShm<'_>,
        opts: &PublishOptions,
        #[cfg(feature = "publish-target")] node: Option<SessionZid>,
    ) -> Result<(), FanoutError> {
        let Some(router) = self.router() else {
            return Ok(());
        };
        let remote = opts.clone().with_locality(Locality::Remote);
        // A put addressed to one node goes to that node's face alone, and only where that node
        // declared its key (`FaceRouter::publish_to`).
        #[cfg(feature = "publish-target")]
        if let Some(node) = node {
            #[cfg(feature = "transport-shm")]
            if let Some(buffer) = shm {
                return router
                    .publish_shm_to(keyexpr, buffer.clone(), &remote, node.as_slice())
                    .map_err(|_| FanoutError::ExceedsCapacity);
            }
            return router
                .publish_to(keyexpr, payload, &remote, node.as_slice())
                .map_err(|_| FanoutError::ExceedsCapacity);
        }
        #[cfg(feature = "transport-shm")]
        if let Some(buffer) = shm {
            return router
                .publish_shm_with(keyexpr, buffer.clone(), &remote)
                .map_err(|_| FanoutError::ExceedsCapacity);
        }
        #[cfg(not(feature = "transport-shm"))]
        let _ = shm;
        router
            .publish_with(keyexpr, payload, &remote)
            .map_err(|_| FanoutError::ExceedsCapacity)
    }

    /// Hand out what the router handed the subscribers it hosts for the session, oldest first,
    /// each to its subscriber's row alone (`Self::hand_routed_sample`). Called with nothing of
    /// the session held.
    fn hand_routed(&self, role: &RouterRole<L, C, Abi>) {
        loop {
            let next = role.local.owed().pop_front();
            let Some((row, sample)) = next else {
                break;
            };
            self.hand_routed_sample(row, &sample);
        }
        #[cfg(feature = "queryable")]
        loop {
            let next = role.local.queries().pop_front();
            let Some(query) = next else {
                break;
            };
            self.hand_routed_query(role, query);
        }
        #[cfg(any(feature = "query", feature = "liveliness"))]
        loop {
            let next = role.local.told().pop_front();
            let Some(event) = next else {
                break;
            };
            match event {
                #[cfg(feature = "query")]
                LocalFaceEvent::Reply(response) => self.hand_routed_reply(role, &response, None),
                #[cfg(feature = "query")]
                LocalFaceEvent::ReplyRead { response, payload } => {
                    self.hand_routed_reply(role, &response, Some(payload));
                }
                #[cfg(feature = "query")]
                LocalFaceEvent::ReplyFinal { request_id } => self.end_routed_leg(request_id),
                #[cfg(feature = "liveliness")]
                LocalFaceEvent::TokenUp {
                    id,
                    keyexpr,
                    interest,
                } => self.hand_routed_token_up(role, id, keyexpr, interest),
                #[cfg(feature = "liveliness")]
                LocalFaceEvent::TokenDown { id, keyexpr } => {
                    let mut owed = Vec::new();
                    role.local.tokens().down(id, keyexpr, &mut owed);
                    self.hand_routed_tokens(owed);
                }
                #[cfg(feature = "liveliness-get")]
                LocalFaceEvent::InterestFinal { interest } => {
                    self.end_routed_tokens_get(role, interest);
                }
                _ => {}
            }
        }
        self.match_in_router(role);
    }

    /// Ask the router again, where its answers are owed (`RoutedMatches`), what the other nodes
    /// declare for each key a write filter of the session counts, the keys read under one hold of
    /// the session's lock and the router asked after it; where an answer moved, the filters'
    /// verdicts are read again and each matching listener owed a change is told it with nothing
    /// held, as a write of a face's tables does.
    fn match_in_router(&self, role: &RouterRole<L, C, Abi>) {
        if !role.matches.owed.swap(false, Ordering::AcqRel) {
            return;
        }
        // Before the tables are read, so a write after the read is told again.
        role.router.tables_looked_at();
        let Some(keys) = self.live().map(|held| {
            tables(&held.0.app)
                .kept_write_filter_rows()
                .map(|(_, row)| (row.plane(), row.key().to_owned(), row.node()))
                .collect::<Vec<_>>()
        }) else {
            return;
        };
        // A filter addressed to one node counts that node's declarations alone.
        let answers = keys
            .into_iter()
            .map(|(plane, key, node)| {
                let declared = match &node {
                    Some(node) => {
                        role.router
                            .matching_to(match_plane(plane), &key, node.as_slice())
                    }
                    None => role
                        .router
                        .matching(match_plane(plane), &key, Locality::Remote),
                };
                (plane, key, node, declared)
            })
            .collect();
        if !role.matches.answer(answers) {
            return;
        }
        let Some(held) = self.live() else {
            return;
        };
        held.0.matching.wrote();
        let changed = self.read_matching(&held.0);
        drop(held);
        self.tell_matching(changed);
    }

    /// Whether the router answers that a node other than this one declared what `plane` counts on
    /// `keyexpr` (`FaceRouter::matching`): what the session's matching status reads of the other
    /// nodes once the router speaks for it; `None` while no router is made. Asked with nothing of
    /// the session held.
    #[cfg(feature = "key-matching-listener")]
    pub(super) fn routed_matching(&self, plane: Plane, keyexpr: &str) -> Option<bool> {
        let router = self.router()?;
        Some(router.matching(match_plane(plane), keyexpr, Locality::Remote))
    }

    /// Ask the session's get `rid` names, on `keyexpr` with `opts`, of the router, whose leg of it
    /// the issue held (`registry::ROUTER_FACE`): the router asks the faces it holds, as it asks for
    /// its own session, or the face of the one node a get addressed to one names
    /// (`FaceRouter::local_get_to`), and tells the replies and the end it routes back to the
    /// session, which hands them to the get's row (`Self::hand_routed`). A query the wire cannot
    /// carry asks nothing, and its leg ends here, which `ended` notes for the caller to hand out.
    /// A value that lies in the buffer of shared memory `shm` rides as the buffer
    /// (`FaceRouter::local_get_shm`, `FaceRouter::local_get_to_shm`): each face whose peer reads
    /// its protocol is sent its descriptor, any other its bytes. Whether the router was asked.
    #[cfg(feature = "query")]
    pub(super) fn route_get(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        keyexpr: &str,
        opts: &wz_session_core::query_options::QueryOptionsOf<'_>,
        #[cfg(feature = "transport-shm")] shm: InShm<'_>,
        ended: &core::cell::Cell<bool>,
    ) -> bool {
        let meta = opts.query_metadata();
        // The router attaches the buffer's descriptor as the value: a query built with the value's
        // bytes as well would carry two, which the chain refuses.
        #[cfg(feature = "transport-shm")]
        let (meta, shm) = {
            let mut meta = meta;
            let shm = shm.map(|buffer| {
                let encoding = meta.value.take().map(|(encoding, _)| encoding);
                (buffer.clone(), encoding.unwrap_or_default())
            });
            (meta, shm)
        };
        let request = wz_session_core::wire_key::WireKey::literal(keyexpr).and_then(|key| {
            wz_session_core::request_build::build_request_query_with_meta(rid, key, &meta).ok()
        });
        let asked = self.router().zip(request).is_some_and(|(router, request)| {
            #[cfg(feature = "transport-shm")]
            if let Some((buffer, encoding)) = shm {
                #[cfg(feature = "get-to-peer")]
                if let Some(node) = opts.target_peer {
                    return router
                        .local_get_to_shm(&request, node.as_slice(), buffer, &encoding)
                        .is_ok();
                }
                return router.local_get_shm(&request, buffer, &encoding).is_ok();
            }
            // A get addressed to one node is sent to that node's face alone.
            #[cfg(feature = "get-to-peer")]
            if let Some(node) = opts.target_peer {
                router.local_get_to(&request, node.as_slice());
                return true;
            }
            router.local_get(&request);
            true
        });
        if asked {
            return true;
        }
        if let Some(mut held) = self.live() {
            held.0.hand().end_routed_leg(rid);
            self.note_ended_gets(&held.0, ended);
        }
        false
    }

    /// Hand `response`, a reply the router routed to the session's get its id names, to that get's
    /// row, read as a face's reply is, its Put value `read` where the router read it out of shared
    /// memory; the get's callback is called with nothing held.
    #[cfg(feature = "query")]
    fn hand_routed_reply(
        &self,
        role: &RouterRole<L, C, Abi>,
        response: &wz_session_core::wire::ResponseOwned,
        read: Option<wz_session_core::link::RxBytes>,
    ) {
        let aliases = wz_router_core::router_forward::local_face_aliases();
        let Some(mut held) = self.live() else {
            return;
        };
        let mut receive = role.local.replies();
        let inbound = match read {
            Some(payload) => receive.take_response_read(response, &aliases, payload),
            None => receive.take_response(response, &aliases),
        };
        let Some(inbound) = inbound else {
            return;
        };
        let reply = inbound.record();
        // The router recorded its routing as it handed the reply to the session's face, as
        // upstream's dispatcher does (`zenoh/src/net/routing/dispatcher/queries.rs` @
        // `interception_point::ROUTE,`), so the session's arrival records its receive alone, as
        // upstream's session does on the response its dispatcher handed it.
        #[cfg(feature = "pubsub-ts-stack")]
        let reply = ReplyRef {
            routed: false,
            ..reply
        };
        #[cfg(feature = "pubsub-ts-stack")]
        let arrived = held.0.hand().arrived_stack(&reply);
        #[cfg(feature = "pubsub-ts-stack")]
        let reply = ReplyRef {
            ts_stack: arrived.as_ref().or(reply.ts_stack),
            ..reply
        };
        let call = held.0.hand().admit_routed_reply(&mut receive, &reply);
        drop(receive);
        drop(held);
        if let Some(call) = call {
            self.make_get_call(call, &reply);
        }
    }

    /// The router told token `id` alive on `keyexpr`, pushed or as the answer to `interest`: the
    /// answer of a liveliness get of the session's is that get's alone, handed to its row once per
    /// key; any other is counted by the liveliness subscribers it reaches and told as they count
    /// it.
    #[cfg(feature = "liveliness")]
    fn hand_routed_token_up(
        &self,
        role: &RouterRole<L, C, Abi>,
        id: u64,
        keyexpr: String,
        interest: Option<u64>,
    ) {
        #[cfg(feature = "liveliness-get")]
        if let Some(asked) = interest {
            let answered = {
                let mut tokens = role.local.tokens();
                tokens
                    .gets
                    .iter_mut()
                    .find(|get| get.interest == asked)
                    .map(|get| {
                        let new = !get.told.contains(&keyexpr);
                        if new {
                            get.told.push(keyexpr.clone());
                        }
                        (get.get, new)
                    })
            };
            if let Some((get, new)) = answered {
                if new {
                    self.hand_routed_token_reply(get, &keyexpr);
                }
                return;
            }
        }
        let mut owed = Vec::new();
        role.local.tokens().up(id, keyexpr, interest, &mut owed);
        self.hand_routed_tokens(owed);
    }

    /// Hand each sample `owed` to its liveliness subscriber's row, in order, by the one hand-out
    /// every token takes (`Self::call_pinned`): its call begun under the session's lock, made after
    /// it. A row undeclared since, and a closed session, are handed nothing.
    #[cfg(feature = "liveliness")]
    fn hand_routed_tokens(&self, owed: Vec<TokenSample>) {
        const {
            assert!(
                wz_session_core::session_tables::PINNED_ROWS > 0,
                "a routed token is handed by a call pinned in the room of every pin"
            );
        }
        for (row, kind, keyexpr, token_id) in owed {
            let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
            {
                let Some(held) = self.live() else {
                    return;
                };
                let Some(call) = tables(&held.0.app).begin_entity(row) else {
                    continue;
                };
                // The room is empty, and holds a call at least.
                let kept = calls.put(call).is_ok();
                debug_assert!(kept, "an empty room holds a call");
            }
            let sample = LivelinessSample {
                kind,
                keyexpr: &keyexpr,
                token_id,
            };
            self.call_pinned(&mut calls, true, Walk::Token(sample, None, None), false);
        }
    }

    /// Ask the session's liveliness get `get` names, on `keyexpr`, of the router, whose leg of it
    /// the issue held: the tokens of the other nodes its tables hold are handed to the get's row
    /// now, and a router above it is asked for the rest, which it answers and ends under an
    /// interest of the session's own (`Self::hand_routed_token_up`, `Self::end_routed_tokens_get`).
    /// Where no router above is asked, the get's leg on the router ends here, which `ended` notes
    /// for the caller to hand out. Whether the router was asked.
    #[cfg(feature = "liveliness-get")]
    pub(super) fn route_snapshot(
        &self,
        get: wz_session_core::session_tables::PendingGetHandle,
        keyexpr: &str,
        ended: &core::cell::Cell<bool>,
    ) -> bool {
        let Some(role) = self.router.get() else {
            if let Some(mut held) = self.live() {
                held.0.hand().end_routed_snapshot(get);
                self.note_ended_gets(&held.0, ended);
            }
            return false;
        };
        let interest = role.local.interest();
        let keys = role.router.local_tokens_alive(keyexpr);
        // Held before a router above is asked, so no answer finds the get missing.
        role.local.tokens().gets.push(RoutedTokensGet {
            interest,
            get,
            told: keys.clone(),
        });
        for key in &keys {
            self.hand_routed_token_reply(get, key);
        }
        if role.router.ask_routers_current_tokens(interest, keyexpr) == 0 {
            role.local
                .tokens()
                .gets
                .retain(|asked| asked.interest != interest);
            if let Some(mut held) = self.live() {
                held.0.hand().end_routed_snapshot(get);
                self.note_ended_gets(&held.0, ended);
            }
        }
        true
    }

    /// Hand the liveliness get `get` names the token alive on `keyexpr` the router told it:
    /// admitted to its row on its leg on the router under the session's lock, the call made after
    /// it.
    #[cfg(feature = "liveliness-get")]
    fn hand_routed_token_reply(
        &self,
        get: wz_session_core::session_tables::PendingGetHandle,
        keyexpr: &str,
    ) {
        let interest_id = u64::from(wz_session_core::session_tables::snapshot_interest_of(get));
        let reply = wz_session_core::declare::liveliness_get::token_reply(interest_id, keyexpr);
        let Some(mut held) = self.live() else {
            return;
        };
        let call = held.0.hand().admit_routed_token(get, &reply);
        drop(held);
        if let Some(call) = call {
            self.make_get_call(call, &reply);
        }
    }

    /// The router above ended the answers to the liveliness get it asked under `interest`: that
    /// get's leg on the router ends, the last ending the get, handed out once the session is let go
    /// of. An interest no get of the session's holds ends nothing.
    #[cfg(feature = "liveliness-get")]
    fn end_routed_tokens_get(&self, role: &RouterRole<L, C, Abi>, interest: u64) {
        let get = {
            let mut tokens = role.local.tokens();
            let Some(at) = tokens.gets.iter().position(|get| get.interest == interest) else {
                return;
            };
            tokens.gets.swap_remove(at).get
        };
        let Some(ended) = self.live_or_unreleased(|core| {
            core.hand().end_routed_snapshot(get);
            self.ended_gets(core)
        }) else {
            return;
        };
        self.end_gets(ended);
    }

    /// The router routed the end of the session's get `rid` names: its leg on the router ends,
    /// the last ending the get answered, which is handed out once the session is let go of.
    #[cfg(feature = "query")]
    fn end_routed_leg(&self, rid: wz_session_core::wire_id::RequestId) {
        let Some(ended) = self.live_or_unreleased(|core| {
            core.hand().end_routed_leg(rid);
            self.ended_gets(core)
        }) else {
            return;
        };
        self.end_gets(ended);
    }

    /// Hand `query`, which the router handed the queryable it hosts for the row the query names,
    /// to that row's callback, with nothing held, as a link's query is handed (`run_queryable`).
    /// The query is answered while the call runs and while the program keeps it
    /// (`Self::keep_routed`), its replies written through the router's hold
    /// (`Self::reply_routed`). A row undeclared since answers nothing: the router's hold is let
    /// go of, and the router sends the query's Final.
    #[cfg(feature = "queryable")]
    fn hand_routed_query(&self, role: &RouterRole<L, C, Abi>, query: RoutedQuery) {
        role.local.answering().push(RoutedAnswer {
            rid: query.rid,
            reply: Arc::clone(&query.reply),
            holds: 1,
            kept: 0,
        });
        let call = self.live().and_then(|held| {
            let handle =
                wz_session_core::session_tables::SubscriberHandle::from_bits(query.row.row)?;
            match tables(&held.0.app).subscriber(handle)?.callback() {
                wz_session_core::row_callback::Listener::Queries(row) => {
                    super::query::QueryableCall::begin(row)
                }
                _ => None,
            }
        });
        match call {
            Some(call) => {
                self.run_queryable(&call, &query.record(), ROUTED_QUERY);
                self.entity_call_ended(call.end());
            }
            None => self.release_routed(query.rid, super::query::Release::Hold),
        }
    }

    /// Keep the query the router handed that `row` names, whose callback this thread runs: one
    /// hold more of it, so its Final waits for the program's release. `None`, holding nothing,
    /// when `row` is not the query this thread's innermost callback answers on this engine.
    #[cfg(feature = "queryable")]
    pub(super) fn keep_routed(
        &self,
        row: wz_capi_port::QueryRow,
    ) -> Result<Option<wz_capi_port::QueryRow>, wz_capi_port::Refusal> {
        let me = core::ptr::from_ref(self) as usize;
        let answers = super::query::answering::HEADS
            .with_innermost(|answer| answer.names(me, ROUTED_QUERY, row.rid))
            .unwrap_or(false);
        let Some(role) = self.router.get().filter(|_| answers) else {
            return Ok(None);
        };
        let mut answering = role.local.answering();
        let Some(answer) = answering.iter_mut().find(|answer| answer.rid == row.rid) else {
            return Ok(None);
        };
        let (Some(holds), Some(kept)) = (answer.holds.checked_add(1), answer.kept.checked_add(1))
        else {
            return Err(wz_capi_port::Refusal::TableFull);
        };
        answer.holds = holds;
        answer.kept = kept;
        Ok(Some(row))
    }

    /// Write one reply to the query the router handed that `rid` names, by `write` into a
    /// responder built as the router's handler's was, which routes it to the face that asked.
    /// `Err(None)` for a query the router no longer answers (its querier gone, or its time out);
    /// `Err(Some(ReplyError::NoQuery))` for one neither handed to a callback running now nor kept.
    #[cfg(feature = "queryable")]
    pub(super) fn reply_routed<R>(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        write: impl FnOnce(&mut dyn ReplyOut) -> R,
    ) -> Result<R, Option<ReplyError>> {
        let reply = self.router.get().and_then(|role| {
            role.local
                .answering()
                .iter()
                .find(|answer| answer.rid == rid)
                .map(|answer| Arc::clone(&answer.reply))
        });
        let Some(reply) = reply else {
            return Err(Some(ReplyError::NoQuery));
        };
        let mut write = Some(write);
        let mut written = None;
        // Out of the list's lock: the reply is routed, which takes the router's tables.
        reply(&mut |out: &mut dyn ReplyOut| {
            if let Some(write) = write.take() {
                written = Some(write(out));
            }
        });
        written.ok_or(None)
    }

    /// Let go of what `release` names of the query the router handed that `rid` names: its
    /// callback's hold as the call returns, or one keep of it as the program lets it go. The last
    /// let go of drops the router's hold, out of the list's lock, and the router sends the Final.
    #[cfg(feature = "queryable")]
    pub(super) fn release_routed(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        release: super::query::Release,
    ) {
        let Some(role) = self.router.get() else {
            return;
        };
        let gone = {
            let mut answering = role.local.answering();
            let Some(at) = answering.iter().position(|answer| answer.rid == rid) else {
                return;
            };
            let Some(answer) = answering.get_mut(at) else {
                return;
            };
            match release {
                super::query::Release::Hold => {}
                // A keep given back twice lets go of no hold of its callback's.
                super::query::Release::Kept if answer.kept > 0 => {
                    answer.kept = answer.kept.saturating_sub(1);
                }
                super::query::Release::Kept | super::query::Release::Turn => return,
            }
            answer.holds = answer.holds.saturating_sub(1);
            (answer.holds == 0).then(|| answering.swap_remove(at))
        };
        drop(gone);
    }

    /// Hand `sample` to the subscriber `row`, by the one hand-out every sample takes
    /// (`Self::call_pinned`): its call begun under the session's lock, made after it. A row
    /// undeclared since the router handed it the sample, and a closed session, are handed nothing.
    fn hand_routed_sample(&self, row: DeclaredRow, sample: &Sample) {
        const {
            assert!(
                wz_session_core::session_tables::PINNED_ROWS > 0,
                "a routed sample is handed by a call pinned in the room of every pin"
            );
        }
        let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
        let record = sample.record();
        {
            let Some(held) = self.live() else {
                return;
            };
            let tables = tables(&held.0.app);
            // An aggregate's row hears for the subscribers on it: each whose key the sample's
            // reaches is handed it, as upstream's session hands a sample to its subscribers
            // (`zenoh/src/api/session.rs` @ `&& key_expr.intersects(&sub.key_expr)`). They are
            // rows of the one table of entities, so the room holds a call on each.
            #[cfg(feature = "open-plan")]
            let holders = (row.table == DeclaredTable::Aggregates)
                .then(|| held.0.engine.aggregation.holders(row));
            #[cfg(not(feature = "open-plan"))]
            let holders: Option<&[DeclaredRow]> = None;
            match holders {
                Some(holders) => {
                    for holder in holders {
                        let reached = holder
                            .handle()
                            .and_then(|handle| tables.subscribers().get(handle))
                            .is_some_and(|sub| {
                                wz_session_core::keyexpr_match::keyexpr_intersects(
                                    sub.key().as_str(),
                                    record.keyexpr,
                                )
                            });
                        if let Some(call) = reached.then(|| tables.begin_entity(*holder)).flatten()
                        {
                            let kept = calls.put(call).is_ok();
                            debug_assert!(kept, "the room holds a call on every subscriber");
                        }
                    }
                }
                None => {
                    let Some(call) = tables.begin_entity(row) else {
                        return;
                    };
                    // The room is empty, and holds a call at least.
                    let kept = calls.put(call).is_ok();
                    debug_assert!(kept, "an empty room holds a call");
                }
            }
        }
        let mut fan = PinnedFanOut::local(record.keyexpr);
        self.call_pinned(&mut calls, true, Walk::Sample(&record, &mut fan), false);
    }

    /// The engine's router, `None` until one is made (`Self::route_faces`).
    pub(super) fn router(&self) -> Option<&CoopRouter<L, C, Abi>> {
        self.router.get().map(|role| &*role.router)
    }

    /// What the admin space answers of the node from its router's tables, for a router
    /// (`is_router`) or another node, by the assembly the tokio engine's node answers from too
    /// (`RouterAdminViews::facts`); `None` while no router is made.
    #[cfg(feature = "admin-space")]
    pub(crate) fn router_admin_facts(
        &self,
        is_router: bool,
    ) -> Option<wz_router_core::router_forward::RouterAdminFacts> {
        self.router()
            .map(|router| router.admin_views().facts(is_router))
    }

    /// Whether the router's wake rang since its last turn: what the session's own entry is read
    /// as owed by besides its due (`direct::Session::session_came`), since a ring from another
    /// thread writes no due of the session's.
    pub(super) fn router_rang(&self) -> bool {
        self.router
            .get()
            .is_some_and(|role| role.owed.woken.load(Ordering::Acquire))
    }

    /// What the router is owed at `now_us`, taken under the session's lock `tick_us` (the
    /// session's `EngineHalf::router_tick_us`) by its bookkeeping
    /// (`direct::Session::serve_session`), which carries it out once the lock is let go of
    /// (`Self::carry_router`): a tick taken moves the next a period on, so the due the hold leaves
    /// as it lets go is the next tick's.
    pub(super) fn router_turn(&self, tick_us: &mut u64, now_us: u64) -> RouterTurn {
        let Some(role) = self.router.get() else {
            return RouterTurn::default();
        };
        // Read, not taken: the ring is taken by the turn's carrying out (`Self::carry_router`), so
        // a bookkeeping whose caller carries nothing of the router leaves it for the next turn.
        let woken = role.owed.woken.load(Ordering::Acquire);
        let ticks = now_us >= *tick_us;
        if ticks {
            *tick_us = now_us.saturating_add(role.period_us);
        }
        RouterTurn { woken, ticks }
    }

    /// Carry out the router's `turn` with nothing of the session held: what it holds for links
    /// that had no room offered to them again where it was woken, and its tick where one is due,
    /// after which what it holds is offered again too, so room a link made with no notice (a
    /// program's send that wrote what the link owed) is found at the latest by the next tick.
    pub(super) fn carry_router(&self, turn: RouterTurn) {
        let Some(role) = self.router.get() else {
            return;
        };
        // Taken here, with the router's own flag of the wake, so a ring after the reading is
        // offered at the next turn and a wait on the router's wake finds none left.
        let woken = turn.woken && role.owed.woken.swap(false, Ordering::AcqRel);
        if woken {
            role.loop_wake.take(Duration::ZERO);
        }
        if turn.ticks {
            RouterInbound::tick(&*role.router);
        }
        if woken || turn.ticks {
            RouterInbound::woken(&*role.router);
        }
        // What the router handed the session's subscribers, handed out with the router's tables
        // let go of.
        self.hand_routed(role);
        #[cfg(feature = "gossip")]
        self.dial_router_named(role);
        // A face the router lets go of is read again: its gate's wake rang this turn, which the
        // offer of what the router holds above may have let go of too.
        if role.gated.load(Ordering::Acquire) != 0 {
            for face in self
                .turned()
                .filter(|face| face.gated().load(Ordering::Acquire))
            {
                if RouterInbound::read_gate(&*role.router, Self::router_gate_id(face)).is_none() {
                    Self::ungate(role, face);
                }
            }
        }
    }

    /// Whether the router does not read some face now (`DirectFace::gated`).
    pub(super) fn router_gates_any(&self) -> bool {
        self.router
            .get()
            .is_some_and(|role| role.gated.load(Ordering::Acquire) != 0)
    }

    /// Ask the router, after a walk of `face` it read, whether it reads the face on: a face whose
    /// messages fill what the router holds for a link with no room is not read until that is sent
    /// (`RouterInbound::read_gate`), as the router's own engine waits on the gate's wake before
    /// it reads the face again. The face's input is then neither taken nor waited for
    /// (`direct::Session::link_wait`), and the gate's wake owes the router the turn that lets
    /// the face go (`Self::carry_router`).
    pub(super) fn gate_face(&self, face: &direct::DirectFace<L, C, Abi>) {
        let Some(role) = self.router.get() else {
            return;
        };
        let id = Self::router_gate_id(face);
        let Some(gate) = RouterInbound::read_gate(&*role.router, id) else {
            return;
        };
        let owed = Arc::clone(&role.owed);
        // Told once for the face's gate, whichever time it is raised: every ring owes one turn.
        let _ = gate.tell_also(move || owed.rouse());
        if !face.gated().swap(true, Ordering::AcqRel) {
            role.gated.fetch_add(1, Ordering::AcqRel);
        }
        // A gate let go of before its wake was told of the engine rang nothing this read takes.
        if RouterInbound::read_gate(&*role.router, id).is_none() {
            Self::ungate(role, face);
        }
    }

    /// Read `face` again (`Self::gate_face`).
    fn ungate(role: &RouterRole<L, C, Abi>, face: &direct::DirectFace<L, C, Abi>) {
        if face.gated().swap(false, Ordering::AcqRel) {
            role.gated.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// `lent`, the rows a read's wait passes over as lent to another read's step, with the faces
    /// the router does not read now (`direct::Session::link_wait`).
    pub(super) fn gated_rows<R: RowsLent>(&self, lent: R) -> GatedRows<'_, R, L, C, Abi> {
        GatedRows {
            lent,
            engine: self.router_gates_any().then_some(self),
        }
    }

    /// How many destinations the router closed for taking none of what it held for them in time;
    /// `None` while no router is made.
    #[cfg(test)]
    pub(crate) fn router_destinations_closed(&self) -> Option<usize> {
        self.router()
            .map(|router| router.egress_destinations_closed())
    }

    /// How many of the session's subscribers the router hosts (`Self::host_in_router`); `None`
    /// while no router is made.
    #[cfg(test)]
    pub(crate) fn router_hosted_subscribers(&self) -> Option<usize> {
        self.router.get().map(|role| {
            role.local
                .hosted()
                .iter()
                .filter(|(_, hosted)| matches!(hosted, Hosted::Subscriber(_)))
                .count()
        })
    }

    /// Whether the router holds a subscriber of another node that meets `keyexpr`; `None` while
    /// no router is made.
    #[cfg(test)]
    pub(crate) fn router_holds_remote_subscriber(&self, keyexpr: &str) -> Option<bool> {
        self.router().map(|router| {
            router.matching(
                MatchPlane::Subscribers,
                keyexpr,
                wz_session_core::locality::Locality::Remote,
            )
        })
    }

    /// How many routers the router's graph of the routers holds, itself among them; `None` while
    /// no router is made.
    #[cfg(test)]
    pub(crate) fn router_routers_known(&self) -> Option<usize> {
        self.router().map(|router| router.routers_net_node_count())
    }

    /// How many of the session's queryables the router hosts (`Self::host_in_router`); `None`
    /// while no router is made.
    #[cfg(all(test, feature = "queryable"))]
    pub(crate) fn router_hosted_queryables(&self) -> Option<usize> {
        self.router.get().map(|role| {
            role.local
                .hosted()
                .iter()
                .filter(|(_, hosted)| matches!(hosted, Hosted::Queryable(_)))
                .count()
        })
    }

    /// How many faces the router does not read now; `None` while no router is made.
    #[cfg(test)]
    pub(crate) fn router_gated_faces(&self) -> Option<usize> {
        self.router().map(|router| router.egress_gated_faces())
    }

    /// Owe the router a turn that offers again what it holds: a link it holds was written what it
    /// owed by a step of its read, which is when a link of this engine makes room.
    pub(super) fn owe_router_room(&self) {
        if let Some(role) = self.router.get() {
            role.owed.woken.store(true, Ordering::Release);
        }
    }

    /// What the router's faces counted, read as a reader of its messages reads it
    /// (`RouterMessagesView::reading`); `None` while no router is made.
    #[cfg(all(test, wz_router_resource_snapshot))]
    pub(crate) fn router_reading(
        &self,
    ) -> Option<wz_session_core::resource_snapshot::BuildMessageReading> {
        self.router().map(|router| router.messages_view().reading())
    }

    /// The router's tick, which writes its tables; `false` while no router is made.
    #[cfg(all(test, wz_router_resource_snapshot))]
    pub(crate) fn router_tick(&self) -> bool {
        self.router().map(RouterInbound::tick).is_some()
    }

    /// The face whose link's peer is `zid`; `None` where no face holds a link to that peer. Read
    /// off the facts beside each face's place, with no lend of it, so a place another thread holds
    /// is found without waiting for it.
    #[cfg(test)]
    fn face_of_peer(&self, zid: &[u8]) -> Option<&direct::DirectFace<L, C, Abi>> {
        let peer = wz_routing_graph::Zid::from_slice(zid);
        self.turned().find(|face| {
            wz_runtime_coop::faces::SiteRow::site(*face)
                .facts()
                .node()
                .is_some_and(|node| wz_routing_graph::Zid::from_slice(node.as_slice()) == peer)
        })
    }

    /// Run `f` holding the send place of the face whose link's peer is `zid`; `false` where no face
    /// holds a link to that peer.
    #[cfg(test)]
    pub(crate) fn with_place_of_peer(&self, zid: &[u8], f: impl FnOnce() + Send) -> bool {
        self.face_of_peer(zid)
            .is_some_and(|face| face.lend_actions(|_| f()).is_some())
    }

    /// Have the router's handle on the face whose link's peer is `zid` watch the face's room
    /// through `waker`, as the router's egress does while it holds messages for the face
    /// (`CoopFace::watch_link_room`); `false` where no face holds a link to that peer.
    #[cfg(test)]
    pub(crate) fn watch_room_of_peer(
        &self,
        zid: &[u8],
        waker: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> bool {
        self.face_of_peer(zid)
            .map(|face| CoopFace::of(face).watch_link_room(waker))
            .is_some()
    }

    /// Whether the router's handle on the face whose link's peer is `zid` finds room to send
    /// `msg`, tried as a leg of the router's forwarding tries it
    /// (`CoopFace::try_send_network_message_qos`); `None` where no face holds a link to that peer.
    #[cfg(test)]
    pub(crate) fn router_try_send_to_peer(&self, zid: &[u8], msg: &NetworkMessage) -> Option<bool> {
        let face = CoopFace::of(self.face_of_peer(zid)?);
        let sent = face.try_send_network_message_qos(msg, true, false, Priority::Data);
        Some(!matches!(sent, Err(Unsent::NoRoom)))
    }

    /// Have the router hold `face`'s link while it is `up`, and let go of it once it is not, or
    /// once the look `brought_up` another link in the face's row: called by the holder of the
    /// face's read slot with nothing else of the session held, as a look carries out what it came
    /// to. Nothing while no router is made.
    pub(super) fn hold_in_router(
        &self,
        face: &direct::DirectFace<L, C, Abi>,
        up: bool,
        brought_up: bool,
    ) {
        let Some(router) = self.router() else {
            return;
        };
        #[cfg(wz_face_joins)]
        if self.hold_joined_in_router(router, face) {
            return;
        }
        let routed = face.routed();
        let id = Self::router_face_id(face);
        if routed.load(Ordering::Relaxed) && (!up || brought_up) {
            RouterInbound::deregister(router, id);
            routed.store(false, Ordering::Relaxed);
            if let Some(role) = self.router.get() {
                Self::ungate(role, face);
            }
        }
        if up && !routed.load(Ordering::Relaxed) {
            self.advertise_ports(router);
            #[cfg(wz_router_resource_snapshot)]
            face.forget_reading();
            RouterInbound::register(router, id, &CoopFace::of(face));
            routed.store(true, Ordering::Relaxed);
        }
    }

    /// Have the router's link-state name this node where its ports are reached from another host,
    /// as bound now (the list a Hello names), before it holds another face: the list it tells a
    /// face then names the ports bound since the last, as upstream's network asks its runtime for
    /// them at each list it builds. Called with nothing of the session held.
    fn advertise_ports(&self, router: &CoopRouter<L, C, Abi>) {
        let Some(role) = self.router.get() else {
            return;
        };
        let Some(listening) = self.live().map(|held| {
            crate::advertised::Advertised::of(held.0.engine.transport.links.listening()).remote
        }) else {
            return;
        };
        let mut advertised = role.advertised.lock();
        if *advertised != listening {
            router.set_self_locators(listening.clone());
            *advertised = listening;
        }
    }

    /// Dial each node the router named since the last turn (`RouterRole::autoconnect`), as the
    /// session's gossip dials the nodes its core names (`Self::dial_gossip_named`): a node a face
    /// reaches, or a dial is under way to, is not dialled again. Called with nothing of the
    /// session held.
    #[cfg(feature = "gossip")]
    fn dial_router_named(&self, role: &RouterRole<L, C, Abi>) {
        let Some(dials) = role.dials.as_ref() else {
            return;
        };
        let named: Vec<wz_router_core::gossip::GossipDial> = dials
            .lock()
            .try_iter()
            .map(|HostDial { zid, locators }| wz_router_core::gossip::GossipDial { zid, locators })
            .collect();
        if !named.is_empty() {
            self.dial_gossip_named(named);
        }
    }

    /// Have the router hold `face`'s link beside the face it joined, while it is joined: what the
    /// link carries is routed as that face's, and the router sends to the peer through the face,
    /// as upstream's transport adds a link to the one it holds
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs` @ `async fn add_link(`) and its
    /// routing is told nothing of the link (`zenoh/src/net/primitives/demux.rs` @
    /// `fn new_link(&self, _link: Link) {}`). Let go of once the link leaves the face. Whether
    /// the row's link is held so: `false` lets `Self::hold_in_router` hand the router a link of
    /// the row's own.
    #[cfg(wz_face_joins)]
    fn hold_joined_in_router(
        &self,
        router: &CoopRouter<L, C, Abi>,
        face: &direct::DirectFace<L, C, Abi>,
    ) -> bool {
        let routed = face.routed();
        let as_joined = face.routed_joined();
        let id = Self::router_face_id(face);
        match face.joined_face() {
            Some(joined) => {
                if !as_joined.load(Ordering::Relaxed) {
                    // A link joins as it comes up, so what the router held of the row is a link
                    // before it, which the look that brought this one up let go of.
                    if routed.load(Ordering::Relaxed) {
                        RouterInbound::deregister(router, id);
                    }
                    RouterInbound::register_joined(
                        router,
                        id,
                        Self::router_face_id(joined),
                        &CoopFace::of(face),
                    );
                    as_joined.store(true, Ordering::Relaxed);
                    routed.store(true, Ordering::Relaxed);
                }
                true
            }
            None => {
                if as_joined.swap(false, Ordering::Relaxed) {
                    RouterInbound::deregister_joined(router, id);
                    routed.store(false, Ordering::Relaxed);
                    if let Some(role) = self.router.get() {
                        Self::ungate(role, face);
                    }
                }
                false
            }
        }
    }

    /// The id the router holds `face` by: its row.
    pub(super) fn router_face_id(face: &direct::DirectFace<L, C, Abi>) -> RouterFaceId {
        RouterFaceId(face.row() as u64)
    }

    /// The id whose gate `face`'s reads wait on (`RouterInbound::read_gate`): the face's own, or,
    /// for a link that joined another row's face, that face's, which the router counts what the
    /// link carries against.
    fn router_gate_id(face: &direct::DirectFace<L, C, Abi>) -> RouterFaceId {
        #[cfg(wz_face_joins)]
        if let Some(joined) = face.joined_face() {
            return Self::router_face_id(joined);
        }
        Self::router_face_id(face)
    }
}

/// The rows a read's wait passes over (`Session::gated_rows`): those lent to another read's
/// step, and, while the router holds back some face's read, the faces it does.
pub(super) struct GatedRows<
    'e,
    R,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    lent: R,
    /// The engine whose faces' gates are read, `None` while it gates none.
    engine: Option<&'e Session<L, C, Abi>>,
}

impl<R: Copy, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Clone
    for GatedRows<'_, R, L, C, Abi>
{
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: Copy, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Copy
    for GatedRows<'_, R, L, C, Abi>
{
}

impl<
        R: RowsLent,
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    > RowsLent for GatedRows<'_, R, L, C, Abi>
{
    fn none(self) -> bool {
        self.lent.none() && self.engine.is_none()
    }

    fn holds(self, at: usize) -> bool {
        self.lent.holds(at)
            || self.engine.is_some_and(|engine| {
                engine
                    .direct
                    .get(at)
                    .is_some_and(|face| face.gated().load(Ordering::Acquire))
            })
    }
}

#[cfg(all(test, feature = "liveliness"))]
mod routed_liveliness {
    use super::*;
    use wz_session_core::session_tables::DeclaredTable;

    fn subscriber(history: bool, heard: &[(&str, u64)]) -> RoutedLiveliness {
        RoutedLiveliness {
            interest: 1,
            row: DeclaredRow {
                table: DeclaredTable::LivelinessSubscribers,
                row: core::num::NonZeroU32::MIN,
            },
            pattern: "demo/**".to_owned(),
            history,
            alive: std::collections::HashMap::new(),
            heard: heard
                .iter()
                .map(|(key, id)| ((*key).to_owned(), *id))
                .collect(),
        }
    }

    fn told(owed: &[TokenSample]) -> Vec<(bool, &str, u64)> {
        owed.iter()
            .map(|(_, kind, key, id)| (*kind == LivelinessSampleKind::Put, key.as_str(), *id))
            .collect()
    }

    /// A key a subscriber was told before the router was made is not told again when the router
    /// answers its history, and its retraction is told under the id it was told it under; a key
    /// it was not told is. Turned red by a count that does not read `RoutedLiveliness::heard` (the
    /// heard key told twice, its retraction under the router's id).
    #[test]
    fn a_key_heard_before_the_router_is_not_told_again() {
        let mut sub = subscriber(true, &[("demo/a", 7)]);
        let mut owed = Vec::new();
        sub.learn(40, "demo/a", true, &mut owed);
        sub.learn(41, "demo/b", true, &mut owed);
        assert_eq!(
            told(&owed),
            [(true, "demo/b", 41)],
            "the heard key is counted, not told"
        );
        owed.clear();
        sub.forget(&[40], "demo/a", 40, &mut owed);
        assert_eq!(
            told(&owed),
            [(false, "demo/a", 7)],
            "gone under the id it was told"
        );
    }

    /// The control: with nothing heard before, the router's history is told, and a key a
    /// subscriber with no history counts is not told until a token on it comes alive after.
    #[test]
    fn a_key_heard_of_no_face_is_told_as_the_router_tells_it() {
        let mut sub = subscriber(true, &[]);
        let mut owed = Vec::new();
        sub.learn(40, "demo/a", true, &mut owed);
        assert_eq!(told(&owed), [(true, "demo/a", 40)]);
        let mut quiet = subscriber(false, &[]);
        owed.clear();
        quiet.learn(40, "demo/a", false, &mut owed);
        assert!(
            owed.is_empty(),
            "a history it did not ask for is counted alone"
        );
        quiet.forget(&[40], "demo/a", 40, &mut owed);
        assert_eq!(told(&owed), [(false, "demo/a", 40)]);
    }
}
