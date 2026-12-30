// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router role on the cooperative engine (`router`): `wz-router-core`'s router over the
//! session's faces, on the host's engine family (`host_router`), owned by the engine.
//!
//! A face is handed to the router as a handle on its row ([`CoopFace`]), and every call the router
//! makes of it lends the link's actions through the face's own send place, as a publish's leg is
//! written: a send waits for the place, a try that finds it held reads as no room, and a face whose
//! place holds no link reads as one whose transport is gone. What it hands a group whose place is
//! held waits in the group's row for the next holder ([`wz_router_core::group_held`]). What the
//! router is handed of a face's records is the read's to give it: a look of a face hands the router the face's link once it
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
//! as it does without the router, and the router sends it to the faces. The rows the router fills
//! for the session are its own, in `wz-router-core`'s local face (`local_face::LocalFace`), and
//! the role drives them.
//!
//! A queryable of the session that answers other nodes is a queryable the router hosts, in the
//! same way: what the router hands it is a query it keeps (`FaceRouter::hold_current_query`),
//! copied and handed by the session's own entry to that queryable's row alone, under a generation
//! of its own that no link takes ([`ROUTED_QUERY`]). Its replies go to the router's hold, which
//! routes them to the face that asked, and the router sends the query's Final once the callback
//! has returned and the program let go of every keep of it.

mod becomes;

use super::push::PutOn;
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
use wz_session_core::owned_send::OwnedSend;
use wz_session_core::qos::Priority;
use wz_session_core::send_wire_error::SendWireError;
use wz_session_core::session_actions::{Unsent, UnsentShared};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::tx_deadline::TxExpiry;

use wz_host_sync::Mutex;
use wz_session_core::bounded::PinRoom;
use wz_session_core::row_callback::ListenerKind;
use wz_session_core::sample::Sample;
use wz_session_core::session_tables::{PinnedFanOut, PinnedSubscribers};

#[cfg(feature = "link-history-gate")]
use super::history_gates::GatedBy;
#[cfg(feature = "query")]
use super::pinned::GetHand;
use super::pinned::{FirstPin, Walk};
#[cfg(feature = "liveliness")]
use wz_router_core::local_face::HeardTokens;
#[cfg(feature = "queryable")]
use wz_router_core::local_face::{AnswerKeep, AnswerRelease, RoutedQuery, RoutedTo};
use wz_router_core::local_face::{HandOut, LocalFace, MatchAnswer, MatchAnswers};
use wz_router_core::router_forward::{LocalFaceEvent, MatchPlane};
#[cfg(feature = "queryable")]
use wz_session_core::query_sink::ReplyOut;

/// What this engine names to run the router over the host's family: its sessions' runtime, a send
/// run where it is asked (no thread of the engine's waits for a link's room on the router's
/// behalf), and the bound of a message its sessions rejoin.
pub(super) struct CoopHost<L, C, Abi>(Infallible, HostNames<L, C, Abi>);

/// The engine's types a host names, held by no value of them.
type HostNames<L, C, Abi> = core::marker::PhantomData<fn() -> (L, C, Abi)>;

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> HostSide
    for CoopHost<L, C, Abi>
{
    type Runtime = LinkRuntime<C, SinkOf<L>>;
    type OffloadRefused = std::io::Error;

    // A chain of fragments waits for room between its fragments: sent on a thread of its own,
    // so no read of the engine's faces waits behind a slow face, as the tokio engine sends it on
    // a blocking thread. The router keeps one chain at a time for each destination and lane.
    fn offload(send: impl FnOnce() + Send + 'static) -> Result<(), std::io::Error> {
        // In the span the read that moves it off runs in, as the read's own work is.
        let caller = wz_platform::caller_span::CallerSpan::current();
        static CHAIN: wz_host_sync::ThreadRole = wz_host_sync::ThreadRole::new("zext-chain");
        wz_host_sync::std_thread::spawn(&CHAIN, move || caller.in_scope(send)).map(drop)
    }

    // A group the session joined is a face of its router (`Session::route_groups`), reached
    // through the group's row as the session's own put on the group reaches it.
    #[cfg(feature = "group")]
    type GroupTx = CoopGroup<L, C, Abi>;

    #[cfg(feature = "group")]
    fn group_push(tx: &CoopGroup<L, C, Abi>, send: OwnedSend) -> bool {
        tx.face.face().relay_to_group(
            send,
            #[cfg(wz_read_leaves)]
            tx.quiet,
        )
    }

    // A build that joins no group hands its router none: the handle has no value.
    #[cfg(not(feature = "group"))]
    type GroupTx = Infallible;

    #[cfg(not(feature = "group"))]
    fn group_push(tx: &Infallible, _: OwnedSend) -> bool {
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
        Arc::new(wz_router_core::shm_relay::NoSharedMemory)
    }
}

/// The router's clock: the session's `clock` itself, so that the router's deadlines, the ages of
/// what it holds and its interceptors' rates run on the clock a program may move.
fn router_clock<C: ClockSource + Clone>(clock: C) -> RouterClock {
    Arc::new(move || clock.now_us())
}

/// The router of a session over `L`, its faces handles on the session's rows.
pub(super) type CoopRouter<L, C, Abi> =
    FaceRouter<CoopFace<L, C, Abi>, HostRouter<CoopHost<L, C, Abi>>>;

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
    /// The session as the router's local face: the subscribers it hosts for the session and what
    /// it handed them.
    local: Arc<LocalFace<Hosted>>,
    /// What the router answered for the keys the session's write filters count, which the
    /// filters and their matching listeners read in its stead (`registry::Peers::declares`).
    matches: Arc<RoutedMatches>,
    /// The nodes the router names to dial, each of which rings the router's wake
    /// (`FaceRouter::enable_autoconnect_into`): `None` for a router that dials none it is told
    /// of.
    #[cfg(feature = "gossip")]
    dials: Option<Mutex<std::sync::mpsc::Receiver<HostDial>>>,
    /// Whether the router holds the session's groups as faces (`Session::route_groups`): set once,
    /// by the call that hands them over.
    #[cfg(feature = "group")]
    routes_groups: AtomicBool,
    /// The digest (`advertised::digest_of`) of the ports the router was told this node is reached
    /// at last (`Session::advertise_ports`): `None` before it was told any.
    ports_told: Mutex<Option<u64>>,
    /// Whether a read hands out what the router handed the session now
    /// (`Session::hand_routed`), and whether another read came for it meanwhile.
    handing: HandOut,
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
    /// A liveliness subscriber of the session, by the interest it asked the router under, which
    /// its row stands under in the tokens it counts (`LocalFace::tokens`).
    #[cfg(feature = "liveliness")]
    Liveliness(u64),
    /// A publisher or a querier of the session (`queryables`), which the router holds the interest
    /// of under its row's word (`Session::ask_in_router`).
    Interest {
        queryables: bool,
    },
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
    /// A liveliness subscriber, told the tokens alive as it asks when `history`.
    #[cfg(feature = "liveliness")]
    Liveliness {
        history: bool,
    },
}

/// Each key the session's faces told a liveliness subscriber alive, by the id of the first token it
/// was told under on it, read as its history reads them (`registry::next_known_token`): what it
/// heard before the router was made.
#[cfg(feature = "liveliness")]
fn heard_before<Abi: EngineCallbacks>(
    app: &registry::App<Abi>,
    faces: &impl registry::FaceSets,
    known: registry::KnownTokens<'_>,
) -> HeardTokens {
    let mut heard = HeardTokens::default();
    let mut cursor = registry::HistoryCursor::START;
    while let Some(key) = registry::next_known_token(app, faces, known, &mut cursor) {
        heard.hear(key, cursor.token_id());
    }
    heard
}

/// The generation a query the router hands a hosted queryable is answered under: a value of the
/// link generations' counter it reaches past no count of links a session makes, read whole by
/// every answer that names it, so none of a link's queries is taken for one of these.
#[cfg(feature = "queryable")]
pub(super) const ROUTED_QUERY: u64 = u64::MAX;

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
    answers: MatchAnswers,
    /// Whether the answers are owed again: the router wrote its tables since they were taken
    /// (`LocalFaceEvent::Changed`), or a filter asked a key they hold no answer for.
    owed: AtomicBool,
    rouse: Arc<RouterOwed>,
}

impl RoutedMatches {
    /// Whether the router answered that a write or a get of `plane` on `key` goes to a node other
    /// than this one: `false`, and the answer owed, for a key the router was not asked yet.
    pub(super) fn declares(&self, plane: Plane, key: &str) -> bool {
        self.answered(sent_plane(plane), key, None)
    }

    /// Whether the router answered that a node other than this one declared what a matching status
    /// of `plane` counts on `key`, by the node's `querier-matching-includes`: as
    /// [`Self::declares`] for a key the router was not asked yet.
    #[cfg(feature = "key-matching-listener")]
    pub(super) fn matches(&self, plane: Plane, key: &str) -> bool {
        self.answered(match_plane(plane), key, None)
    }

    /// Whether the router answered that the one node `node` names declared what `plane` counts
    /// on `key` (`FaceRouter::matching_to`), as [`Self::declares`] reads the other nodes: `false`,
    /// and the answer owed, for a key and a node the router was not asked yet.
    #[cfg(feature = "publish-target")]
    pub(super) fn declares_at(&self, plane: Plane, key: &str, node: &[u8]) -> bool {
        self.answered(sent_plane(plane), key, Some(node))
    }

    fn answered(&self, plane: MatchPlane, key: &str, node: Option<&[u8]>) -> bool {
        let answered = self.answers.answered(plane, key, node);
        answered.unwrap_or_else(|| {
            self.owe();
            false
        })
    }

    fn owe(&self) {
        self.owed.store(true, Ordering::Release);
        self.rouse.rouse();
    }
}

/// What a write filter counts (`Session::filter_keys`).
type FilterKey = (MatchPlane, String, Option<SessionZid>);

/// What the router counts for a write filter of `plane` that an entity's writes or gets are held
/// back by: the nodes they are sent to.
fn sent_plane(plane: Plane) -> MatchPlane {
    match plane {
        Plane::Subscribers => MatchPlane::Subscribers,
        Plane::Queryables { complete_required } => MatchPlane::Answering { complete_required },
    }
}

/// What the router counts for a matching status of `plane`.
#[cfg(feature = "key-matching-listener")]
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
            answers: MatchAnswers::default(),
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
            LocalFaceEvent::Reply { .. }
            | LocalFaceEvent::ReplyRead { .. }
            | LocalFaceEvent::ReplyFinal { .. } => {
                told.tell(event);
                changed.rouse.rouse();
            }
            #[cfg(feature = "liveliness")]
            LocalFaceEvent::TokenUp { .. }
            | LocalFaceEvent::TokenDown { .. }
            | LocalFaceEvent::InterestFinal { .. } => {
                told.tell(event);
                changed.rouse.rouse();
            }
            #[cfg(not(feature = "query"))]
            LocalFaceEvent::Reply { .. }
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
            local,
            matches,
            #[cfg(feature = "gossip")]
            dials: None,
            #[cfg(feature = "group")]
            routes_groups: AtomicBool::new(false),
            ports_told: Mutex::new(None),
            handing: HandOut::default(),
        }
    }

    /// What the router declares of the other nodes for each of `keys`; a filter addressed to one
    /// node counts that node's declarations alone.
    fn match_answers(&self, keys: Vec<FilterKey>) -> Vec<MatchAnswer> {
        keys.into_iter()
            .map(|(plane, key, node)| {
                let declared = match &node {
                    Some(node) => self.router.matching_to(plane, &key, node.as_slice()),
                    None => self.router.matching(plane, &key, Locality::Remote),
                };
                MatchAnswer {
                    plane,
                    key,
                    node,
                    declared,
                }
            })
            .collect()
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
        self.local.let_go_of_queries();
    }
}

/// What the router is owed at a turn of the session's own entry (`Session::router_turn`).
#[derive(Clone, Copy, Default)]
pub(super) struct RouterTurn {
    /// Its wake rang: what it holds for links with no room is offered again.
    woken: bool,
    /// Its tick is due.
    ticks: bool,
    /// The session holds no router yet and is owed one: the first link to a remote south of it came
    /// up (`Session::hold_first_south`).
    pub(super) becomes: bool,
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
    fn read<U>(&self, f: impl FnOnce(&LinkHandle<C, SinkOf<L>>) -> U) -> Option<U> {
        self.face().lend_actions(
            direct::PlaceKey::unlocked().waiting(direct::Waiter::Program),
            f,
        )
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

/// A group of the session as the router holds it: a handle on the group's row, through whose send
/// place the router hands it what it routes there (`DirectFace::relay_to_group`).
#[cfg(feature = "group")]
pub(super) struct CoopGroup<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
{
    face: CoopFace<L, C, Abi>,
    /// The look the session's last read left for the steps after it, which what the row keeps for the
    /// group's next step takes away.
    #[cfg(wz_read_leaves)]
    quiet: &'static direct::SessionQuiet,
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> FaceIo
    for CoopFace<L, C, Abi>
{
    fn peer_zid(&self) -> Option<SessionZid> {
        self.read(|actions| actions.peer_session_zid()).flatten()
    }

    fn peer_whatami_wire(&self) -> Option<u8> {
        self.read(|actions| actions.peer_whatami_wire()).flatten()
    }

    fn verified_peer_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        self.read(|actions| actions.verified_peer_zid()).flatten()
    }

    // A face with no link up is sent no query.
    fn request_id_bits(&self) -> wz_session_core::wire_id::RequestIdBits {
        self.read(|actions| actions.request_id_bits())
            .unwrap_or(wz_session_core::wire_id::RequestIdBits::Wide)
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
        self.read(|actions| actions.try_send_network_message_qos(msg, reliable, express, priority))
            .unwrap_or(Err(Unsent::Failed(SendWireError::TransportUnavailable)))
    }

    fn try_send_encoded_push_qos(
        &self,
        push: SplicedPush<'_>,
        reliable: bool,
        express: bool,
        priority: Priority,
    ) -> Result<(), UnsentShared> {
        self.read(|actions| actions.try_send_encoded_push_qos(push, reliable, express, priority))
            .unwrap_or(Err(UnsentShared::Failed(
                SendWireError::TransportUnavailable,
            )))
    }

    fn hold_replies(&self) -> bool {
        self.read(|actions| actions.hold_replies()).unwrap_or(false)
    }

    // A reply the link lost of those held is lost as one sent alone is: the router ends the query.
    fn release_replies(&self) {
        let _ = self.read(|actions| actions.release_replies(true));
    }

    // A link of this engine tells no watcher of its room: the read that wrote what the link owed
    // owes the router its offer (`Session::owe_router_room`).
    fn watch_link_room(&self, _waker: Option<Arc<dyn Fn() + Send + Sync>>) {}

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

    // As the link's handshake left it, which is done before the router holds its face; a face
    // whose link went reads no table.
    fn key_table_reading(&self) -> wz_session_core::driver_loop::KeyTableReading {
        self.read(|actions| actions.key_table_reading())
            .unwrap_or_default()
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
        FaceIo::peer_zid(self).map(|zid| zid.to_vec())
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
    /// (`Self::hold_in_router`). Answers how many links it holds. The walk is made in the reader's
    /// seat, as a read's turns are, waited for while another sits there: it is called with nothing
    /// of the session held, never from a callback a read makes, and not beside the read task of a
    /// session with one reader, which sits for its run.
    pub fn route_faces(&self) -> usize {
        let routed = {
            let _seat = self.seat.sit_when_free(self);
            self.routes_from_here();
            self.turned().filter(|face| self.route_face(face)).count()
        };
        #[cfg(feature = "threads")]
        self.hand_over_close();
        routed
    }

    /// Make the engine's router, once, with the session's own entities and the groups it joined its
    /// faces: what a node's opening makes before its first face comes up (`Self::begin_links`),
    /// which is all [`Self::route_faces`] does while no face is up. Called in the reader's seat,
    /// with no face's read slot held.
    pub(super) fn routes_from_here(&self) {
        if self.router.get().is_none() {
            let made = self.with_faces_lent(true, |faces| self.make_node(faces));
            self.tell_becoming(made.flatten());
            #[cfg(feature = "group")]
            self.route_groups();
        }
    }

    /// How many of the session's links the engine's router holds, read off the faces' rows with no
    /// seat taken: what a test asks beside a read task.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn links_routed(&self) -> usize {
        self.turned()
            .filter(|face| face.routed().load(Ordering::Relaxed))
            .count()
    }

    /// How many slices of shared memory the session sent on each link it holds that the link's
    /// peer has not acknowledged, in the order of the faces' rows: what the counters the link
    /// named in its Open message still count (`ShmAuthSegment::owed`).
    #[cfg(all(test, feature = "transport-shm"))]
    pub(crate) fn links_owed_shm(&self) -> Vec<u32> {
        let segment = self
            .live()
            .and_then(|core| core.0.engine.transport.shm.clone())
            .expect("the session offers shared memory");
        self.turned()
            .filter_map(|face| {
                face.lend_actions(
                    direct::PlaceKey::unlocked().waiting(direct::Waiter::Program),
                    |actions| actions.link.tx.shm_handoff(),
                )
            })
            .map(|handoff| {
                handoff.map_or(0, |handoff| {
                    let ids = handoff.counters();
                    ids.iter().map(|id| segment.segment().owed(*id)).sum()
                })
            })
            .collect()
    }

    /// Hand the engine's router each group the session joined as a face of its own
    /// (`FaceRouter::attach_mcast_group`), once the router and the groups' rows are both made:
    /// called where either is made, the later call handing them over. From then on what a member
    /// sends is the router's to route (`DirectSink::routes_group_record`), and the session's own
    /// puts reach the groups through the router alone (`Self::put_on_faces`). Nothing of the
    /// session is held as the router takes them, as its tables are never taken under the
    /// session's lock.
    #[cfg(feature = "group")]
    pub(super) fn route_groups(&self) {
        let Some(role) = self.router.get() else {
            return;
        };
        if self.direct.group_rows().next().is_none()
            || role.routes_groups.swap(true, Ordering::AcqRel)
        {
            return;
        }
        for (at, row) in self.direct.group_rows() {
            let group = CoopGroup {
                face: CoopFace::of(row),
                // SAFETY: the session outlives its router, which alone holds the handle, where it lay
                // when the handle was made, as the row does (`CoopFace::of`).
                #[cfg(wz_read_leaves)]
                quiet: unsafe { NonNull::from(&self.quiet).as_ref() },
            };
            role.router
                .attach_mcast_group(group, self.group_reads_shm(at));
        }
        #[cfg(feature = "access-acl-multicast")]
        self.tell_group_links();
    }

    /// Tell the engine's router the link of each group the session governs as the join read it
    /// (`FaceRouter::set_mcast_group_link`): a router left without it holds every rule narrowed
    /// by protocol or NIC as one that may judge the group, as it holds a face's link it cannot
    /// tell. Called where the router takes the groups and where the groups are joined, since a
    /// node's router is made before its groups are, and the later call tells it.
    #[cfg(feature = "access-acl-multicast")]
    pub(super) fn tell_group_links(&self) {
        let Some(role) = self.router.get() else {
            return;
        };
        // A node holds one group (`admit_node_groups`), so the router's one group link is its.
        let subject = self.live().and_then(|held| {
            self.direct.group_rows().find_map(|(at, _)| {
                let nth = super::group::NthGroup::at_place(at)?;
                groups_of(&held.0.faces)
                    .slot(nth.row())?
                    .governed()
                    .and_then(|cells| cells.link_subject().cloned())
            })
        });
        if let Some(subject) = subject {
            role.router.set_mcast_group_link(subject);
        }
    }

    /// Tell the engine's router what the members of its group are, as the tokio engine's group
    /// tells its router after each change of them (`FaceRouter::set_mcast_group_members`,
    /// `FaceRouter::set_mcast_group_subs`): the zids of the members that are routers, among which
    /// it elects the group's gateway, and the keys the members' subscribers declared, which it
    /// advertises to its clients and the nodes it federates with. Read under the session's lock
    /// and told with it let go of, as the router's tables are never taken under it.
    #[cfg(feature = "group")]
    pub(super) fn tell_group_members(&self) {
        let Some(role) = self
            .router
            .get()
            .filter(|role| role.routes_groups.load(Ordering::Acquire))
        else {
            return;
        };
        let mut routers = Vec::new();
        let mut subs = alloc::collections::BTreeSet::new();
        {
            let Some(held) = self.live() else {
                return;
            };
            let faces = &held.0.faces;
            for (at, _) in self.direct.group_rows() {
                if let Some(group) = super::group_at(faces, at) {
                    routers.extend(
                        group
                            .members()
                            .filter(|(_, facts)| facts.whatami == wz_session_core::WhatAmI::Router)
                            .map(|(_, facts)| facts.zid.as_slice().to_vec()),
                    );
                }
                if let Some(place) = faces.get(at) {
                    subs.extend(
                        place
                            .row
                            .peer
                            .remote_subscribers()
                            .iter_declared()
                            .map(|(_, key)| key.to_owned()),
                    );
                }
            }
        }
        routers.sort_unstable();
        routers.dedup();
        let subs: Vec<String> = subs.into_iter().collect();
        role.router.set_mcast_group_members(&routers);
        role.router.set_mcast_group_subs(&subs);
    }

    /// How many routers the router has counted at most among its group's members
    /// (`FaceRouter::mcast_member_peak`); `None` while no router is made. Read by the test of
    /// a node's group alone (`tests/router_group.rs`).
    #[cfg(all(
        test,
        feature = "app-transport",
        feature = "multicast-beside-unicast",
        feature = "key-matching-listener"
    ))]
    pub(crate) fn router_group_member_peak(&self) -> Option<usize> {
        self.router().map(|router| router.mcast_member_peak())
    }

    /// How many keys of its group's subscribers the router has held at most
    /// (`FaceRouter::group_subs_advertised_peak`); `None` while no router is made. Read by
    /// the test of a node's group alone (`tests/router_group.rs`).
    #[cfg(all(
        test,
        feature = "app-transport",
        feature = "multicast-beside-unicast",
        feature = "key-matching-listener"
    ))]
    pub(crate) fn router_group_subs_peak(&self) -> Option<usize> {
        self.router()
            .map(|router| router.group_subs_advertised_peak())
    }

    /// Whether the engine's router holds the session's groups (`Self::route_groups`).
    #[cfg(feature = "group")]
    pub(super) fn routes_groups(&self) -> bool {
        self.router
            .get()
            .is_some_and(|role| role.routes_groups.load(Ordering::Acquire))
    }

    /// Whether the group whose row lies at place `at` is one of shared memory
    /// (`GroupFaces::group_shm`): sent a buffer as its descriptor by the router, as the session's
    /// own put sends it one.
    #[cfg(feature = "group")]
    fn group_reads_shm(&self, at: usize) -> bool {
        #[cfg(feature = "transport-shm")]
        {
            let Some(nth) = super::group::NthGroup::at_place(at) else {
                return false;
            };
            self.live()
                .is_some_and(|held| held.0.group_shm(nth.row()).is_some())
        }
        #[cfg(not(feature = "transport-shm"))]
        {
            let _ = at;
            false
        }
    }

    /// The role of a router of `engine`'s session, of the zid `zid`, before it is the session's: it
    /// holds no face and hosts nothing yet (`Self::make_node`).
    fn role_of(
        &self,
        engine: &EngineHalf<L, C, Abi>,
        zid: wz_routing_graph::Zid,
    ) -> RouterRole<L, C, Abi> {
        // The router's deadlines (a destination's hold, a query's) are the session's: on its
        // clock, which a program may move, and not the wall's.
        let role = RouterRole::new(Self::router_of(engine, zid), self.reader_wake.clone());
        #[cfg(feature = "gossip")]
        let role = {
            let mut role = role;
            if let Some(policy) = Self::autoconnect_of(engine, zid) {
                role.autoconnect(policy);
            }
            role
        };
        role
    }

    /// The node `engine`'s session is, or becomes at its first link to a remote south of it.
    fn node_of(engine: &EngineHalf<L, C, Abi>) -> Option<&crate::NodeAsk> {
        let config = &engine.config;
        config.node.as_ref().or(config.node_at_south.as_ref())
    }

    /// The router of the session `engine` holds, of the zid `zid`, on the session's clock: the
    /// node its config states (`CoopConfig::node`), or the one it becomes
    /// (`CoopConfig::node_at_south`), of the session's role, under its policies
    /// and limits and keeping its south apart as the node states; a router under zenoh's own
    /// values for a session that states none.
    fn router_of(
        engine: &EngineHalf<L, C, Abi>,
        zid: wz_routing_graph::Zid,
    ) -> CoopRouter<L, C, Abi> {
        let clock = router_clock(engine.clock.clone());
        let Some(node) = Self::node_of(engine) else {
            crate::wall::none_is_told_to(
                &engine.clock,
                "a router of a session that states no node",
            );
            return Self::reading_shared_memory(
                engine,
                CoopRouter::with_clock_keyed(zid, clock, engine.router_keys),
            );
        };
        let router = CoopRouter::for_node_with_clock_keyed(
            engine.config.whatami,
            zid,
            clock,
            node.timestamping,
            &engine.policy,
            &node.runtime_limits,
            engine.router_keys,
        );
        let router = match crate::wall::told_by(&engine.clock) {
            None => router,
            Some(wall) => {
                router.with_node_clock(wz_node_time::node_clock::NodeHlc::for_node_over_source_by(
                    zid.as_slice(),
                    engine.config.whatami,
                    node.timestamping,
                    wall,
                    &engine.policy,
                    &node.runtime_limits,
                ))
            }
        };
        let router = router
            .with_drop_future_timestamp(node.drop_future_timestamp)
            .with_limits(&engine.limits)
            .with_south_partition(node.south.clone());
        // A closed session handed no set takes no key, as the router it was made does.
        #[cfg(feature = "key-set-closed")]
        let router = match engine.key_set {
            Some(set) => router.with_key_set(set),
            None => router,
        };
        // A node's namespace is its session's face's, which its router decorates; its links
        // carry none (`CoopConfig::link_namespace`), so the keys the router forwards for the
        // other nodes are not moved into it.
        #[cfg(feature = "routing-namespace")]
        let router = match engine.namespace.clone() {
            Some(namespace) => router.with_local_namespace(namespace),
            None => router,
        };
        // Whether the graphs the router floods carry the nodes past the next hop
        // (`scouting/gossip/multihop`).
        #[cfg(feature = "gossip")]
        if let Some(gossip) = &engine.config.gossip {
            router.set_gossip_multihop(gossip.policy.multihop);
        }
        // Both are in place before the router holds a face: the bound is read as an interest is
        // sent on, and a link carries its weight from the first flood of the graph it joins.
        if let Some(timeout) = node.interest_timeout {
            router.set_interest_timeout(timeout);
        }
        if !node.link_weights.is_empty() {
            router.update_router_link_weights(node.link_weights.clone());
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
    /// matcher deciding (a router's default one admits nobody). `None` for a session that states
    /// no node or does not gossip, and for a client, which gossip introduces to nobody.
    #[cfg(feature = "gossip")]
    fn autoconnect_of(
        engine: &EngineHalf<L, C, Abi>,
        zid: wz_routing_graph::Zid,
    ) -> Option<wz_routing_graph::AutoConnect> {
        Self::node_of(engine)?;
        if engine.config.whatami == WhatAmI::Client {
            return None;
        }
        let policy = &engine.config.gossip.as_ref()?.policy;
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
                        // not told again (`Self::count_standing_tokens`).
                        #[cfg(feature = "liveliness")]
                        ListenerKind::Tokens => {
                            let history = row.liveliness().is_some_and(|live| live.history());
                            (
                                HostAs::Liveliness { history },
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
            // Undeclared since the rows were read, its undeclaration may have found nothing hosted.
            if !self.stands(row) {
                self.unhost_in_router(row);
            }
        }
        let filters: Vec<WriteFilterHandle> = match self.live() {
            Some(held) => tables(&held.0.app)
                .kept_write_filters()
                .into_iter()
                .flat_map(|filters| filters.iter().map(|(filter, _)| filter).collect::<Vec<_>>())
                .collect(),
            None => return,
        };
        for filter in filters {
            self.ask_in_router(filter);
            let stands = self
                .live()
                .is_some_and(|held| tables(&held.0.app).kept_write_filter(filter).is_some());
            if !stands {
                self.unhost_in_router(DeclaredRow::of(filter));
            }
        }
    }

    /// Whether the entity `row` names is declared still.
    fn stands(&self, row: DeclaredRow) -> bool {
        self.live()
            .is_some_and(|held| tables(&held.0.app).entity_of(row).is_some())
    }

    /// Have the router hold the interest of the session's publisher or querier whose write filter
    /// is `filter`: its admin space lists the entity by it, and a peer node asks the routers it
    /// is linked to for what matches the entity's key (`FaceRouter::declare_local_interest`), since
    /// the session tells its faces nothing once it has a router. On the key of the aggregate that
    /// includes the publisher's, as upstream declares the aggregate in its stead
    /// (`zenoh/src/api/session.rs` @ `.aggregated_publishers`). Nothing while no router is made,
    /// for an entity that writes to the session alone, for the filter of a matching listener or of
    /// an aggregate, which is no entity, and for one the router holds already.
    pub(super) fn ask_in_router(&self, filter: WriteFilterHandle) {
        let Some(role) = self.router.get() else {
            return;
        };
        let (key, queryables) = {
            let Some(held) = self.live() else {
                return;
            };
            let tables = tables(&held.0.app);
            let Some(row) = tables
                .kept_write_filter(filter)
                .filter(|row| row.is_entitys() && row.counts_peers())
            else {
                return;
            };
            let key = row.key();
            let queryables = row.plane().interest_kind()
                == wz_session_core::session_tables::InterestKind::Queryables;
            #[cfg(feature = "open-plan")]
            let key = (!queryables)
                .then(|| held.0.engine.aggregation.publisher_aggregate(key))
                .flatten()
                .unwrap_or(key);
            (key.to_owned(), queryables)
        };
        let word = DeclaredRow::of(filter).to_bits();
        role.local.host(word, || {
            role.router.declare_local_interest(word, &key, queryables);
            Hosted::Interest { queryables }
        });
    }

    /// Have the router hold the interest of write filter `filter`'s entity as the filter's row
    /// says now: once its destination may have changed, which says whether the router holds one
    /// (`Self::ask_in_router`). An interest held already that is still owed keeps its place.
    pub(super) fn ask_in_router_anew(&self, filter: WriteFilterHandle) {
        if self.router.get().is_none() {
            return;
        }
        let reaches_peers = self.live().is_some_and(|held| {
            tables(&held.0.app)
                .kept_write_filter(filter)
                .is_some_and(|row| row.counts_peers())
        });
        if reaches_peers {
            self.ask_in_router(filter);
        } else {
            self.unhost_in_router(DeclaredRow::of(filter));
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
        // Hosted under the hold of the rows the router hosts, so no other host of the row runs
        // beside it.
        role.local.host(row.to_bits(), || {
            let local = Arc::clone(&role.local);
            let owed = Arc::clone(&role.owed);
            match kind {
                HostAs::Subscriber => {
                    let handler = Box::new(move |sample: &SampleRef<'_>| {
                        local.owe(row, Sample::from_record(sample));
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
                            let rid = local.next_rid();
                            let to = RoutedTo {
                                row,
                                // Read while the face's own read routes its query, so the link
                                // is the one that carried it.
                                #[cfg(feature = "link-history-gate")]
                                link: held.read_asker(|face| direct::link_generation(face.face())),
                            };
                            local.hand_query(RoutedQuery::of(to, rid, query, Arc::new(held)));
                            owed.rouse();
                        },
                    );
                    role.router.host_queryable_from(
                        id,
                        keyexpr,
                        complete,
                        Locality::Remote,
                        handler,
                    );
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
                HostAs::Liveliness { history } => {
                    // Counted already under the session's lock, as the row was made
                    // (`Self::counts_liveliness_subscriber`) or the router was: the interest is
                    // the one it asks under.
                    let interest = role.local.tokens().subscribe(
                        role.local.interest(),
                        row,
                        keyexpr,
                        history,
                        HeardTokens::default(),
                    );
                    role.router
                        .ask_local_tokens(interest, keyexpr, true, history);
                    Hosted::Liveliness(interest)
                }
            }
        });
    }

    /// Have the router let go of the session's subscriber `row` it hosts
    /// (`Self::host_in_router`). Nothing for a row it does not host.
    pub(super) fn unhost_in_router(&self, row: DeclaredRow) {
        let Some(role) = self.router.get() else {
            return;
        };
        // Before the look below: a subscriber whose declaration a link refused is counted and
        // not hosted.
        #[cfg(feature = "liveliness")]
        if row.table == DeclaredTable::LivelinessSubscribers {
            role.local.tokens().unsubscribe(row);
        }
        let Some(id) = role.local.unhost(row.to_bits()) else {
            return;
        };
        match id {
            Hosted::Subscriber(id) => {
                role.router.unhost_subscriber(id);
            }
            Hosted::Interest { queryables } => {
                role.router
                    .undeclare_local_interest(row.to_bits(), queryables);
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
            }
        }
    }

    /// Send the session's own `put` on `keyexpr` by `opts` to the faces, through
    /// its `router`, which routes it as a put of its local face: to each face whose peer declared
    /// its key. A payload that lies in a buffer of shared memory is routed as the buffer
    /// (`FaceRouter::publish_shm_with`): each face whose peer reads its protocol is sent its
    /// descriptor, any other its bytes, as the session's own legs send it without the router. The
    /// session's own subscribers are handed it by the session (`Self::publish_to_subscribers`),
    /// so the router is asked for the faces alone. Refused when
    /// the router cannot build the put or it is past what a face may be sent whole, a bound every
    /// face shares. A put addressed to one node, by its options or by its publisher's row (`node`),
    /// is sent to that node's face alone, where that node declared its key.
    pub(super) fn route_own_put(
        &self,
        router: &CoopRouter<L, C, Abi>,
        keyexpr: &str,
        put: &PutOn<'_>,
        opts: &wz_session_core::publish_options::PublishOptions,
        #[cfg(feature = "publish-target")] node: Option<SessionZid>,
        #[cfg(feature = "link-history-gate")] gate: Option<GatedBy>,
    ) -> Result<(), FanoutError> {
        let payload = put.payload;
        #[cfg(feature = "transport-shm")]
        let shm = put.shm;
        let remote = opts.clone().with_locality(Locality::Remote);
        // A gated publisher's put goes to the faces its gates admit alone, asked as the router
        // picks each.
        #[cfg(feature = "link-history-gate")]
        if let Some(gate) = gate {
            #[cfg(feature = "publish-target")]
            let to = node.as_ref().map(SessionZid::as_slice);
            #[cfg(not(feature = "publish-target"))]
            let to = None;
            let goes = |face: RouterFaceId| {
                usize::try_from(face.0).map_or(true, |at| self.gate_admits(gate, at))
            };
            #[cfg(feature = "transport-shm")]
            if let Some(buffer) = shm {
                return router
                    .publish_shm_gated(keyexpr, buffer.clone(), &remote, to, &goes)
                    .map_err(|_| FanoutError::ExceedsCapacity);
            }
            return router
                .publish_gated(keyexpr, payload, &remote, to, &goes)
                .map_err(|_| FanoutError::ExceedsCapacity);
        }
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
        router
            .publish_with(keyexpr, payload, &remote)
            .map_err(|_| FanoutError::ExceedsCapacity)
    }

    /// Hand out what the router handed the subscribers it hosts for the session, oldest first,
    /// each to its subscriber's row alone (`Self::hand_routed_sample`). Called with nothing of
    /// the session held. One read hands out at a time, so the callbacks run in the order the router
    /// handed the session each event, a reply's Final after the reply, as upstream's session is
    /// called inside its link's read (`zenoh/src/api/session.rs` @
    /// `fn send_response(&self, msg: &mut Response) {`). A read that finds another handing out
    /// marks what it came for owed and leaves it to that read, which reads the mark as it lets go
    /// and hands out again.
    fn hand_routed(&self, role: &RouterRole<L, C, Abi>) {
        role.handing.hand(|| {
            while let Some((row, sample)) = role.local.next_owed() {
                self.hand_routed_sample(row, &sample);
            }
            #[cfg(feature = "queryable")]
            while let Some(query) = role.local.next_query() {
                self.hand_routed_query(role, query);
            }
            #[cfg(any(feature = "query", feature = "liveliness"))]
            while let Some(event) = role.local.next_told() {
                match event {
                    #[cfg(feature = "query")]
                    LocalFaceEvent::Reply {
                        response,
                        link_peer,
                    } => self.hand_routed_reply(role, &response, None, link_peer),
                    #[cfg(feature = "query")]
                    LocalFaceEvent::ReplyRead {
                        response,
                        payload,
                        link_peer,
                    } => self.hand_routed_reply(role, &response, Some(payload), link_peer),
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
                        role.local.tokens().down(id, keyexpr);
                        self.hand_counted_tokens(role);
                    }
                    #[cfg(feature = "liveliness-get")]
                    LocalFaceEvent::InterestFinal { interest } => {
                        self.end_routed_tokens_get(role, interest);
                    }
                    _ => {}
                }
            }
        });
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
        let Some(keys) = self.live().map(|held| Self::filter_keys(&held.0)) else {
            return;
        };
        if !role.matches.answers.keep(role.match_answers(keys)) {
            return;
        }
        let Some(held) = self.live() else {
            return;
        };
        held.0.matching.wrote();
        let changed = self.matching_moved(&held.0);
        drop(held);
        self.tell_matching(changed);
    }

    /// What each write filter of the session counts: its plane, a matching status's for the filter
    /// of a listener on a key, its key and the one node it is addressed to.
    fn filter_keys(core: &EngineState<L, C, Abi>) -> Vec<FilterKey> {
        tables(&core.app)
            .kept_write_filter_rows()
            .map(|(_, row)| {
                let plane = sent_plane(row.plane());
                #[cfg(feature = "key-matching-listener")]
                let plane = if row.is_key_listeners() {
                    match_plane(row.plane())
                } else {
                    plane
                };
                (plane, row.key().to_owned(), row.node())
            })
            .collect()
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

    /// Ask `query`, the session's get `rid` names, on `keyexpr` of the router, whose leg of it
    /// the issue held (`registry::ROUTER_PLACE`): the router asks the faces it holds, as it asks for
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
        query: &wz_session_core::query_parts::QueryAsk<'_>,
        #[cfg(feature = "transport-shm")] shm: InShm<'_>,
        ended: &core::cell::Cell<Option<super::EndedGets>>,
    ) -> bool {
        // The router attaches the buffer's descriptor as the value: a query built with the value's
        // bytes as well would carry two, which the chain refuses.
        #[cfg(feature = "transport-shm")]
        let shm = shm.map(|buffer| {
            let encoding = query.parts.value.map(|(encoding, _)| encoding.to_hint());
            (buffer.clone(), encoding.unwrap_or_default())
        });
        #[cfg(feature = "transport-shm")]
        let asked = wz_session_core::query_parts::QueryParts {
            value: query.parts.value.filter(|_| shm.is_none()),
            ..query.parts
        };
        #[cfg(not(feature = "transport-shm"))]
        let asked = query.parts;
        let request = wz_session_core::wire_key::WireKey::literal(keyexpr).and_then(|key| {
            wz_session_core::request_build::build_request_query_of(
                rid,
                key,
                &asked,
                self.query_form,
            )
            .ok()
        });
        let asked = self.router().zip(request).is_some_and(|(router, request)| {
            #[cfg(feature = "transport-shm")]
            if let Some((buffer, encoding)) = shm {
                #[cfg(feature = "get-to-peer")]
                if let Some(node) = query.target_peer {
                    return router
                        .local_get_to_shm(&request, node.as_slice(), buffer, &encoding)
                        .is_ok();
                }
                return router.local_get_shm(&request, buffer, &encoding).is_ok();
            }
            // A get addressed to one node is sent to that node's face alone.
            #[cfg(feature = "get-to-peer")]
            if let Some(node) = query.target_peer {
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
            self.note_ended_gets(&mut held.0, ended);
        }
        false
    }

    /// Hand `response`, a reply the router routed to the session's get its id names, to that get's
    /// row, read as a face's reply is, its Put value `read` where the router read it out of shared
    /// memory, and naming `link_peer` as the node at the far end of the link it came over; the
    /// get's callback is called with nothing held.
    #[cfg(feature = "query")]
    fn hand_routed_reply(
        &self,
        role: &RouterRole<L, C, Abi>,
        response: &wz_session_core::wire::ResponseOwned,
        read: Option<wz_session_core::link::RxBytes>,
        link_peer: Option<wz_session_core::session_zid::SessionZid>,
    ) {
        let aliases = wz_router_core::router_forward::local_face_aliases();
        let Some(mut held) = self.live() else {
            return;
        };
        // The router routes a node's telling of the query's timeout as any reply: a get past its
        // deadline ends before it is admitted (`Self::time_out_due_gets`).
        self.time_out_due_gets(&mut held.0);
        let inbound = {
            let mut receive = role.local.replies();
            match read {
                Some(payload) => receive.take_response_read(response, &aliases, payload),
                None => receive.take_response(response, &aliases),
            }
        };
        let Some(inbound) = inbound else {
            self.end_held(held);
            return;
        };
        let reply = inbound.record().stating_link_peer(link_peer);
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
        let call = held.0.hand().admit_routed_reply(&reply);
        let ended = self.ended_gets(&mut held.0);
        drop(held);
        if let Some(call) = call {
            self.call_get(GetHand::Reply(&reply, call));
        }
        self.end_gets(ended);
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
            let answered = role.local.tokens().answer_get(asked, &keyexpr);
            if let Some((get, new)) = answered {
                if new {
                    self.hand_routed_token_reply(get, &keyexpr);
                }
                return;
            }
        }
        role.local.tokens().up(id, keyexpr, interest);
        self.hand_counted_tokens(role);
    }

    /// Count the session's own token `id`, which came alive on `key` or, with `None`, went, with
    /// the tokens its router told it, and whether it did: not in a session with no router. Asked
    /// under the session's lock, by the hold that wrote the token's row, so a subscriber's row
    /// made under that lock stands before the token or after it in both tables. What it owes is
    /// handed once the lock is let go of (`Self::hand_own_token_counted`).
    #[cfg(feature = "liveliness-to-self")]
    pub(super) fn counts_own_token(&self, id: u64, key: Option<&str>) -> bool {
        let Some(role) = self.router.get() else {
            return false;
        };
        let mut tokens = role.local.tokens();
        match key {
            Some(key) => tokens.own_up(id, key),
            None => tokens.own_down(id),
        }
        true
    }

    /// Hand what the session's own token owes the subscribers (`Self::counts_own_token`), on this
    /// thread or the one that hands out now. Called with nothing of the session held.
    #[cfg(feature = "liveliness-to-self")]
    pub(super) fn hand_own_token_counted(&self) {
        if let Some(role) = self.router.get() {
            self.hand_counted_tokens(role);
        }
    }

    /// Count the liveliness subscriber `row` on `pattern`, whose row this hold of the session's
    /// lock made, among those the router's tokens and the session's own reach: from here a token
    /// is news to it. Nothing in a session with no router.
    #[cfg(feature = "liveliness")]
    pub(super) fn counts_liveliness_subscriber(
        &self,
        row: DeclaredRow,
        pattern: &str,
        history: bool,
    ) {
        if let Some(role) = self.router.get() {
            role.local.tokens().subscribe(
                role.local.interest(),
                row,
                pattern,
                history,
                HeardTokens::default(),
            );
        }
    }

    /// Count in `role`, the router being made, the liveliness entities the session holds as it is:
    /// its own tokens, where the ABI tells it them, then its subscribers, each with the keys its
    /// faces told it. Under the hold that sets the router, so an entity of the session's stands
    /// here or finds the router as its row is made.
    #[cfg(feature = "liveliness")]
    fn count_standing_tokens(
        role: &RouterRole<L, C, Abi>,
        app: &registry::App<Abi>,
        faces: &impl registry::FaceSets,
        #[cfg(feature = "liveliness-to-self")] tells_own: bool,
    ) {
        let mut tokens = role.local.tokens();
        #[cfg(feature = "liveliness-to-self")]
        if tells_own {
            for (_, row) in tables(app).tokens().iter() {
                tokens.own_up(u64::from(row.id()), row.key().as_str());
            }
        }
        for (handle, row) in tables(app).entity_rows() {
            let Some(live) = row.liveliness() else {
                continue;
            };
            let declared = DeclaredRow {
                table: DeclaredTable::LivelinessSubscribers,
                ..DeclaredRow::of(handle)
            };
            tokens.subscribe(
                role.local.interest(),
                declared,
                row.key().as_str(),
                live.history(),
                heard_before(
                    app,
                    faces,
                    registry::KnownTokens::of_faces(row.key().asked(), row.links()),
                ),
            );
        }
    }

    /// Hand each sample the counted tokens owe to its liveliness subscriber's row, in the order they
    /// were judged (`LocalFace::hand_token_samples`), by the one hand-out every token takes
    /// (`Self::call_pinned`): its call begun under the session's lock, made after it. A row
    /// undeclared since, and a closed session, are handed nothing.
    #[cfg(feature = "liveliness")]
    fn hand_counted_tokens(&self, role: &RouterRole<L, C, Abi>) {
        const {
            assert!(
                wz_session_core::session_tables::PINNED_ROWS > 0,
                "a routed token is handed by a call pinned in the room of every pin"
            );
        }
        role.local
            .hand_token_samples(|(row, kind, keyexpr, token_id)| {
                let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
                {
                    let Some(held) = self.live() else {
                        return;
                    };
                    let Some(call) = tables(&held.0.app).begin_entity(row) else {
                        return;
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
                self.call_pinned(
                    &mut calls,
                    FirstPin::Made(true),
                    &mut Walk::Token(sample, None, false),
                    false,
                );
            });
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
        ended: &core::cell::Cell<Option<super::EndedGets>>,
    ) -> bool {
        let Some(role) = self.router.get() else {
            if let Some(mut held) = self.live() {
                held.0.hand().end_routed_snapshot(get);
                self.note_ended_gets(&mut held.0, ended);
            }
            return false;
        };
        let interest = role.local.interest();
        let keys = role.router.local_tokens_alive(keyexpr);
        // Held before a router above is asked, so no answer finds the get missing.
        role.local.tokens().ask(interest, get, keys.clone());
        for key in &keys {
            self.hand_routed_token_reply(get, key);
        }
        if role.router.ask_routers_current_tokens(interest, keyexpr) == 0 {
            role.local.tokens().end_get(interest);
            if let Some(mut held) = self.live() {
                held.0.hand().end_routed_snapshot(get);
                self.note_ended_gets(&mut held.0, ended);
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
        let Some(mut held) = self.live() else {
            return;
        };
        // A get that stands no more is handed nothing.
        let Some(interest_id) = tables(&held.0.app).snapshot_interest(get) else {
            return;
        };
        let reply =
            wz_session_core::declare::liveliness_get::token_reply(u64::from(interest_id), keyexpr);
        let admitted = held.0.hand().admit_token(
            get,
            (registry::ROUTER_PLACE, 0),
            &reply,
            #[cfg(wz_leaves_answers)]
            &mut None,
        );
        let call = admitted.call();
        drop(held);
        if let Some(call) = call {
            self.call_get(GetHand::Reply(&reply, call));
        }
    }

    /// The router above ended the answers to the liveliness get it asked under `interest`: that
    /// get's leg on the router ends, the last ending the get, handed out once the session is let go
    /// of. An interest no get of the session's holds ends nothing.
    #[cfg(feature = "liveliness-get")]
    fn end_routed_tokens_get(&self, role: &RouterRole<L, C, Abi>, interest: u64) {
        let Some(get) = role.local.tokens().end_get(interest) else {
            return;
        };
        let Some(ended) = self.live_or_unreleased(|core| {
            self.time_out_due_gets(core);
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
            // A Final routed after the get's deadline finds the get that deadline ended
            // (`Self::time_out_due_gets`).
            self.time_out_due_gets(core);
            core.hand().end_routed_leg(rid);
            self.ended_gets(core)
        }) else {
            return;
        };
        self.end_gets(ended);
    }

    /// Hand `query`, which the router handed the queryable it hosts for the row the query names,
    /// to that row's callback, with nothing held (`run_queryable`).
    /// The query is answered while the call runs and while the program keeps it
    /// (`Self::keep_routed`), its replies written through the router's hold
    /// (`Self::reply_routed`). A row undeclared since answers nothing: the router's hold is let
    /// go of, and the router sends the query's Final. The replies written while the call runs leave
    /// with that Final where the session of the link that asked holds them for it
    /// (`query-replies-with-final`), and by themselves where the program keeps the query.
    #[cfg(feature = "queryable")]
    fn hand_routed_query(&self, role: &RouterRole<L, C, Abi>, query: RoutedQuery) {
        let reply = Arc::clone(query.reply());
        let held = reply.hold_replies();
        role.local.begin_answer(query.rid(), Arc::clone(&reply));
        let call = self.live().and_then(|held| {
            let handle =
                wz_session_core::session_tables::SubscriberHandle::from_bits(query.to().row.row)?;
            tables(&held.0.app)
                .subscriber(handle)?
                .callback()
                .begin_of(ListenerKind::Queries)
        });
        match call {
            Some(call) => {
                let call = super::EntityInHand::new(self, call);
                self.run_queryable(
                    call.row(),
                    &query.record(),
                    ROUTED_QUERY,
                    // No gate names a query that came over no link of the session's.
                    #[cfg(feature = "link-history-gate")]
                    query.to().link.unwrap_or(ROUTED_QUERY),
                );
            }
            None => {
                self.release_routed(query.rid(), super::query::Release::Hold);
            }
        }
        if held {
            drop(query);
            reply.end_with_replies();
        }
    }

    /// Keep the query the router handed that `row` names while the router answers it, from
    /// whichever thread makes the keep: one hold more of it, so its Final waits for the program's
    /// release. `None`, holding nothing, for a query the router no longer answers.
    #[cfg(feature = "queryable")]
    pub(super) fn keep_routed(
        &self,
        row: wz_capi_port::QueryRow,
    ) -> Result<Option<wz_capi_port::QueryRow>, wz_capi_port::Refusal> {
        let Some(role) = self.router.get() else {
            return Ok(None);
        };
        match role.local.keep_answer(row.rid) {
            AnswerKeep::Kept => Ok(Some(row)),
            AnswerKeep::NotAnswering => Ok(None),
            AnswerKeep::CountFull => Err(wz_capi_port::Refusal::TableFull),
        }
    }

    /// Write one reply to the query the router handed that `rid` names, staged from `answer` as
    /// `from` names it into a responder built as the router's handler's was, which routes it to
    /// the face that asked. Nothing, refusing nothing, for a query the router no longer answers
    /// (its querier gone, or its time out); [`ReplyError::NoQuery`] for one neither handed to a
    /// callback running now nor kept, and [`ReplyError::NoRoom`] for one whose answer is given up.
    #[cfg(feature = "queryable")]
    pub(super) fn reply_routed(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        answer: &wz_session_core::query_sink::QueryAnswer<'_>,
        from: wz_session_core::query_sink::ReplyFrom<'_>,
    ) -> Result<(), ReplyError> {
        let role = self.router.get().ok_or(ReplyError::NoQuery)?;
        let reply = role.local.answer_reply(rid)?;
        // The router's responder holds no clock of the session, so a reply left bare is stamped
        // before it is handed one.
        #[cfg(feature = "node-clock")]
        let (stamp, mut stamped);
        #[cfg(feature = "node-clock")]
        let answer = match answer {
            wz_session_core::query_sink::QueryAnswer::Sample(parts) if parts.wants_stamp() => {
                stamp = self.reply_clock().and_then(|clock| clock.next_stamp());
                stamped = **parts;
                stamped.timestamp = stamp
                    .as_ref()
                    .map(wz_session_core::reply_stage::ReplyStamp::parts);
                &wz_session_core::query_sink::QueryAnswer::Sample(&stamped)
            }
            _ => answer,
        };
        let mut staged = Ok(());
        // Out of the list's lock: the reply is routed, which takes the router's tables.
        reply.reply(&mut |out: &mut dyn ReplyOut| staged = answer.write_as(from, out));
        // Its requester was handed an Err in its place (`ReplyPass`).
        if staged == Err(ReplyError::PayloadTooLarge) {
            role.local.answer_cut(rid);
        }
        staged
    }

    /// The program gives up the answer to the query the router handed that `rid` names: it takes no
    /// other reply, and its end leaves behind an Err (`Self::release_routed`).
    #[cfg(feature = "replay-cache")]
    pub(super) fn give_up_routed(&self, rid: wz_session_core::wire_id::RequestId) {
        if let Some(role) = self.router.get() {
            role.local.give_up_answer(rid);
        }
    }

    /// Whether the query the router handed that `rid` names is being answered: its callback runs
    /// or the program keeps it.
    #[cfg(feature = "replay-cache")]
    pub(super) fn answers_routed(&self, rid: wz_session_core::wire_id::RequestId) -> bool {
        self.router
            .get()
            .is_some_and(|role| role.local.answers(rid))
    }

    /// Let go of what `release` names of the query the router handed that `rid` names: its
    /// callback's hold as the call returns, or one keep of it as the program lets it go. The last
    /// let go of drops the router's hold, out of the list's lock, and the router sends the Final,
    /// behind an Err where the program gave the answer up. Whether this ended the answer with every
    /// reply of it gone to its requester.
    #[cfg(feature = "queryable")]
    pub(super) fn release_routed(
        &self,
        rid: wz_session_core::wire_id::RequestId,
        release: super::query::Release,
    ) -> bool {
        let Some(role) = self.router.get() else {
            return false;
        };
        let release = match release {
            super::query::Release::Hold => AnswerRelease::Hold,
            // A keep given back twice lets go of no hold of its callback's.
            super::query::Release::Kept => AnswerRelease::Keep,
            super::query::Release::Turn => return false,
        };
        let Some(end) = role.local.release_answer(rid, release) else {
            return false;
        };
        #[cfg(feature = "replay-cache")]
        if end.owes_err {
            use wz_session_core::query_sink::{ErrParts, QueryAnswer, ReplyFrom};
            let cut = ErrParts::new(
                None,
                None,
                wz_session_core::reply_stage::ReplyParts::CUT_PAYLOAD,
            );
            end.reply.reply(&mut |out: &mut dyn ReplyOut| {
                // A query the router no longer answers is told nothing, as its Final is not.
                let _ = QueryAnswer::Err(&cut).write_as(ReplyFrom::default(), out);
            });
        }
        end.whole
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
        let record = sample.record();
        let mut fan = PinnedFanOut::local(record.keyexpr);
        // An aggregate's holders are pinned a room at a time in the order they were declared,
        // which is their ids' order: each room goes on past the last id the room before it pinned,
        // and the walk reaches no holder declared after its first room filled (`bar`, the next id
        // then), as a walk of the one table of entities does (`SessionTables::pin`).
        let (mut after, mut bar) = (0u64, u64::MAX);
        loop {
            let mut calls = PinnedSubscribers::<CoopRows<Abi>>::new();
            let whole = {
                let Some(held) = self.live() else {
                    return;
                };
                let tables = tables(&held.0.app);
                // An aggregate's row hears for the subscribers on it: each whose key the sample's
                // reaches is handed it, as upstream's session hands a sample to its subscribers
                // (`zenoh/src/api/session.rs` @ `&& key_expr.intersects(&sub.key_expr)`).
                #[cfg(feature = "open-plan")]
                let holders = (row.table == DeclaredTable::Aggregates)
                    .then(|| held.0.engine.aggregation.holders(row));
                #[cfg(not(feature = "open-plan"))]
                let holders: Option<&[DeclaredRow]> = None;
                match holders {
                    Some(holders) => {
                        let mut whole = true;
                        for holder in holders {
                            let Some(id) = holder
                                .handle()
                                .and_then(|handle| tables.subscribers().get(handle))
                                .filter(|sub| {
                                    wz_session_core::keyexpr_match::keyexpr_intersects(
                                        sub.key().as_str(),
                                        record.keyexpr,
                                    )
                                })
                                .map(|sub| u64::from(sub.id()))
                            else {
                                continue;
                            };
                            if id <= after || id >= bar {
                                continue;
                            }
                            if calls.room_left() == 0 {
                                if bar == u64::MAX {
                                    bar = tables.next_entity_id().map_or(u64::MAX, u64::from);
                                }
                                whole = false;
                                break;
                            }
                            if let Some(call) = tables.begin_entity(*holder) {
                                let kept = calls.put(call).is_ok();
                                debug_assert!(kept, "room for the call was found before it began");
                            }
                            after = id;
                        }
                        whole
                    }
                    None => {
                        let Some(call) = tables.begin_entity(row) else {
                            return;
                        };
                        // The room is empty, and holds a call at least.
                        let kept = calls.put(call).is_ok();
                        debug_assert!(kept, "an empty room holds a call");
                        true
                    }
                }
            };
            self.call_pinned(
                &mut calls,
                FirstPin::Made(true),
                &mut Walk::Sample(&record, &mut fan),
                false,
            );
            if whole {
                return;
            }
        }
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
    /// as owed by besides its due (`direct::Session::session_due_us`), since a ring from another
    /// thread writes no due of the session's.
    pub(super) fn router_rang(&self) -> bool {
        self.router
            .get()
            .is_some_and(|role| role.owed.woken.load(Ordering::Acquire))
    }

    /// What the router is owed at `now_us`, taken under the session's lock `tick_us` (the
    /// session's `EngineHalf::router_tick_us`) by its bookkeeping
    /// (`direct::Session::serve_session`), which carries it out once the lock is let go of
    /// (`Self::carry_router`): a tick taken moves the next a period on from its own due
    /// (`wz_session_core::dues::next_due`), so the due the hold leaves as it lets go is the next
    /// tick's.
    pub(super) fn router_turn(&self, tick_us: &mut u64, now_us: u64) -> RouterTurn {
        let Some(role) = self.router.get() else {
            return RouterTurn {
                becomes: now_us >= *tick_us,
                ..RouterTurn::default()
            };
        };
        // Read, not taken: the ring is taken by the turn's carrying out (`Self::carry_router`), so
        // a bookkeeping whose caller carries nothing of the router leaves it for the next turn.
        let woken = role.owed.woken.load(Ordering::Acquire);
        // A turn of the declarations a face is told in turns was given its time since the last tick,
        // with a ring (`FaceRouter::replay_due_us`).
        if let Some(due) = role.router.replay_due_us() {
            *tick_us = due.min(*tick_us);
        }
        let ticks = now_us >= *tick_us;
        if ticks {
            let next = wz_session_core::dues::next_due(*tick_us, now_us, role.period_us);
            // Trees due before the next period ends are computed when they are due, and those due
            // now by the tick this one carries out; the declarations told in turns alike.
            let dues = [role.router.trees_due_us(), role.router.replay_due_us()];
            let later = dues.into_iter().flatten().filter(|&due| due > now_us);
            *tick_us = later.fold(next, u64::min);
        }
        RouterTurn {
            woken,
            ticks,
            becomes: false,
        }
    }

    /// Carry out the router's `turn` with nothing of the session held: what it holds for links
    /// that had no room offered to them again where it was woken, and its tick where one is due,
    /// after which what it holds is offered again too, so room a link made with no notice (a
    /// program's send that wrote what the link owed) is found at the latest by the next tick.
    /// Hand out what the router handed the session, as a read's turn does after its offer of what
    /// the router holds: a test's thread beside the one the world steps the session on.
    #[cfg(all(test, feature = "queryable", feature = "query"))]
    pub(crate) fn hand_routed_now(&self) {
        if let Some(role) = self.router.get() {
            self.hand_routed(role);
        }
    }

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
            role.router.tick_due();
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
        if self.router_gates_any() {
            for face in self
                .turned()
                .filter(|face| face.gated().load(Ordering::Acquire))
            {
                if RouterInbound::read_gate(&*role.router, Self::router_gate_id(face)).is_none() {
                    self.ungate(face);
                }
            }
        }
    }

    /// Whether some face is not read now (`DirectFace::gated`), by the router or until one is made.
    pub(super) fn router_gates_any(&self) -> bool {
        self.gated_faces.load(Ordering::Acquire) != 0
    }

    /// Ask the router, after a walk of `face` it read, whether it reads the face on: a face whose
    /// messages fill what the router holds for a link with no room is not read until that is sent
    /// (`RouterInbound::read_gate`), as the router's own engine waits on the gate's wake before
    /// it reads the face again. The face's input is then neither taken nor waited for
    /// (`direct::Session::seat_wait`), and the gate's wake owes the router the turn that lets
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
        self.gate(face);
        // A gate let go of before its wake was told of the engine rang nothing this read takes.
        if RouterInbound::read_gate(&*role.router, id).is_none() {
            self.ungate(face);
        }
    }

    /// Read `face` no more, until it is let go of (`Self::ungate`).
    fn gate(&self, face: &direct::DirectFace<L, C, Abi>) {
        if !face.gated().swap(true, Ordering::AcqRel) {
            self.gated_faces.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Read `face` again (`Self::gate`).
    fn ungate(&self, face: &direct::DirectFace<L, C, Abi>) {
        if face.gated().swap(false, Ordering::AcqRel) {
            self.gated_faces.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// `lent`, the rows a read's wait passes over as lent to another read's step, with the faces
    /// the router does not read now (`direct::Session::seat_wait`).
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

    /// How long the router's ticks lie apart, in milliseconds; `None` while no router is made.
    #[cfg(test)]
    pub(crate) fn router_period_ms(&self) -> Option<u64> {
        self.router.get().map(|role| role.period_us / 1_000)
    }

    /// How many of the session's subscribers the router hosts (`Self::host_in_router`); `None`
    /// while no router is made.
    #[cfg(test)]
    pub(crate) fn router_hosted_subscribers(&self) -> Option<usize> {
        self.router.get().map(|role| {
            role.local
                .hosted_where(|hosted| matches!(hosted, Hosted::Subscriber(_)))
        })
    }

    /// How many of the session's publishers and queriers the router holds the interest of
    /// (`Self::ask_in_router`), the queriers where `queryables`; `None` while no router is made.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn router_held_interests(&self, queryables: bool) -> Option<usize> {
        self.router.get().map(|role| {
            role.local
                .hosted_where(|hosted| *hosted == Hosted::Interest { queryables })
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

    /// What the router reports of each link of its graph of the routers, by the zid at its far end;
    /// `None` while no router is made.
    #[cfg(test)]
    pub(crate) fn router_links_reported(&self) -> Option<wz_routing_graph::LinksInfo> {
        self.router().map(|router| router.router_links_info())
    }

    /// How many of the session's queryables the router hosts (`Self::host_in_router`); `None`
    /// while no router is made.
    #[cfg(all(test, feature = "queryable"))]
    pub(crate) fn router_hosted_queryables(&self) -> Option<usize> {
        self.router.get().map(|role| {
            role.local
                .hosted_where(|hosted| matches!(hosted, Hosted::Queryable(_)))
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
        self.face_of_peer(zid).is_some_and(|face| {
            face.lend_actions(
                direct::PlaceKey::unlocked().waiting(direct::Waiter::Program),
                |_| f(),
            )
            .is_some()
        })
    }

    /// Whether the link to the peer `zid` took a put of `value` on `keyexpr` from the router's
    /// handle on its face, tried as a leg of the router's forwarding tries it: as the bytes
    /// encoded once for every face where `encoded` (`CoopFace::try_send_encoded_push_qos`), else
    /// as a message of the face's own (`CoopFace::try_send_network_message_qos`). `None` where no
    /// face holds a link to that peer.
    #[cfg(test)]
    pub(crate) fn router_try_send_to_peer(
        &self,
        zid: &[u8],
        keyexpr: &str,
        value: &[u8],
        encoded: bool,
    ) -> Option<bool> {
        let face = CoopFace::of(self.face_of_peer(zid)?);
        let push = wz_session_core::push_build::build_push_literal(keyexpr, value)
            .expect("a put of a short value");
        Some(if encoded {
            let encoded = wz_session_core::encoded_push::RelayPush::leaf(&push, keyexpr)
                .expect("a literal key")
                .encode();
            face.try_send_encoded_push_qos(encoded.spliced(), true, false, Priority::Data)
                .is_ok()
        } else {
            let msg = NetworkMessage::Push(Box::new(push));
            face.try_send_network_message_qos(&msg, true, false, Priority::Data)
                .is_ok()
        })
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
        let Some(role) = self.router.get() else {
            return;
        };
        let router = &*role.router;
        #[cfg(wz_face_joins)]
        if self.hold_joined_in_router(router, face) {
            return;
        }
        let routed = face.routed();
        let id = Self::router_face_id(face);
        if routed.load(Ordering::Relaxed) && (!up || brought_up) {
            RouterInbound::deregister(router, id);
            routed.store(false, Ordering::Relaxed);
            self.ungate(face);
        }
        if up && !routed.load(Ordering::Relaxed) {
            let held = CoopFace::of(face);
            if Self::refused_by(router, id, &held) {
                return;
            }
            self.advertise_ports(role);
            #[cfg(wz_router_resource_snapshot)]
            face.forget_reading();
            let said = self.hand_peer_over(face);
            RouterInbound::register(router, id, &held);
            RouterInbound::adopt(router, id, &said);
            routed.store(true, Ordering::Relaxed);
        }
    }

    /// Whether `router` refuses the face `id`, `held`: a remote the region rules cannot place, or a
    /// second north link of a client node, is refused before the router holds it, and its session
    /// closed with the reason upstream closes a transport its runtime refused with
    /// (`io/zenoh-transport/src/unicast/manager.rs` @ `self.notify_new_transport_unicast(&t),`).
    fn refused_by(
        router: &CoopRouter<L, C, Abi>,
        id: RouterFaceId,
        held: &CoopFace<L, C, Abi>,
    ) -> bool {
        let Some(why) = RouterInbound::refuses_face(router, held) else {
            return false;
        };
        wz_session_core::diag_warn!("router: refusing link {} -- {why}", id.0);
        let _ = held.read(|actions| actions.close_refused());
        true
    }

    /// What `face`'s peer declared and asked of the session before the router held its link,
    /// taken out of the session's record of the face for the router to hold from here
    /// (`RouterInbound::adopt`): the router reads the link from now on, so it is the one that
    /// hears the peer retract or cancel any of it, and the peer, which said it once, does not say
    /// it again. Nothing once the session is closed.
    fn hand_peer_over(&self, face: &direct::DirectFace<L, C, Abi>) -> Vec<NetworkMessage> {
        let Some(mut held) = self.live() else {
            return Vec::new();
        };
        let Some(place) = held.0.faces.face_mut(face.row()) else {
            return Vec::new();
        };
        place
            .row
            .peer
            .hand_over(wz_session_core::policy::DeclareQosExt::Stamped)
    }

    /// `AddedFaces::connectors_told` of a session whose router reads its faces: the router holds
    /// what each peer declared and hears the gossip. `None` for a session with no router. Read
    /// with nothing of the session held, as the router's tables are taken.
    #[cfg(any(feature = "gossip", feature = "open-plan"))]
    pub(super) fn routed_connectors_told(&self, declares: bool) -> Option<bool> {
        let role = self.router.get()?;
        let (up, gossips) = self.live().map(|held| {
            let up: Vec<_> = held.0.connectors_up().collect();
            (up, held.0.engine.config.gossip.is_some())
        })?;
        let told = up.iter().all(|&(at, _, ends)| {
            let id = RouterFaceId(at as u64);
            let ended = ends && role.router.initial_declarations_owed(id) == Some(false);
            ended || (!(declares && ends) && (!gossips || role.router.list_told(id)))
        });
        Some(told && role.router.autoconnects_pending() == 0)
    }

    /// `facts` of the link of the face at place `place`, its declarations read synced as the
    /// router reads the peer's side where it holds the face: the end of the peer's initial
    /// declarations was handed over with the face, and the router reads the link since
    /// (`Self::hand_peer_over`). `side` is the session's side of the sync, none of a group's
    /// member. Read with nothing of the session held, as the router's tables are taken.
    #[cfg(feature = "link-facts")]
    pub(super) fn synced_where_routed(
        &self,
        facts: wz_capi_port::LinkFacts,
        side: told::SyncSide,
    ) -> wz_capi_port::LinkFacts {
        let Some((place, ours, peer_hat)) = side else {
            return facts;
        };
        let Some(owed) = self
            .router()
            .and_then(|router| router.initial_declarations_owed(RouterFaceId(place as u64)))
        else {
            return facts;
        };
        wz_capi_port::LinkFacts {
            declarations_synced: wz_capi_port::LinkFacts::synced(ours, peer_hat, !owed),
            ..facts
        }
    }

    /// Count the links of the session's faces into `counts` where it routes, and whether it does:
    /// the peer's side of each link's sync is the router's to read with nothing of the session
    /// held (`Self::synced_where_routed`), so each face is counted whole in a hold of its own.
    #[cfg(feature = "link-facts")]
    pub(super) fn count_routed(&self, counts: &mut wz_capi_port::SessionLinkCounts) -> bool {
        if self.router().is_none() {
            return false;
        }
        let mut from = 0;
        while let Some(face) = self
            .live()
            .and_then(|core| core.0.counted_face_from(&self.direct, from))
        {
            from = face.at.saturating_add(1);
            let (facts, side) = face.said;
            counts.count(&self.synced_where_routed(facts, side), face.links);
        }
        true
    }

    /// Have the router's link-state name this node where its ports are reached from another host,
    /// as bound now (the list a Hello names), as the session's ports are bound and before it holds
    /// another face: the list it tells a face then names the ports bound since the last. The host's
    /// addresses are read, for a port on the unspecified one, where the ports changed and nowhere
    /// else, as upstream reads them as it binds one
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `fn print_locators(&self) {`), so a face that
    /// comes up beside ports that stand costs a comparison. Called with nothing of the session held.
    fn advertise_ports(&self, role: &RouterRole<L, C, Abi>) {
        // Held until the router is told, so a face another read brings up meanwhile is told of them.
        let mut told = role.ports_told.lock();
        let reached = {
            let Some(held) = self.live() else {
                return;
            };
            let transport = &held.0.engine.transport;
            let ports = Some(crate::advertised::digest_of(transport.port_locators()));
            if *told == ports {
                return;
            }
            *told = ports;
            crate::advertised::Advertised::of(transport.port_locators()).remote
        };
        role.router.set_self_locators(reached);
    }

    /// Have the router name the ports the open bound: the session's own where it is a node already,
    /// and otherwise, for a session that becomes one (`CoopConfig::node_at_south`) and listens, the
    /// router it becomes that node with, made here with no face (`EngineHalf::role_ahead`). A client
    /// dials and never listens, so none comes to a session with no port, which makes none.
    pub(super) fn ports_bound(&self) {
        if let Some(role) = self.router.get() {
            self.advertise_ports(role);
            return;
        }
        let zid = wz_routing_graph::Zid::from_slice(&wz_capi_port::SessionApi::zid(self));
        let Some(role) = self.live().and_then(|held| {
            let engine = &held.0.engine;
            let becomes = engine.config.node_at_south.is_some() && engine.config.listen.count > 0;
            becomes.then(|| self.role_of(engine, zid))
        }) else {
            return;
        };
        self.advertise_ports(&role);
        if let Some(mut held) = self.live() {
            held.0.engine.role_ahead = Some(role);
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
                    self.ungate(face);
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
