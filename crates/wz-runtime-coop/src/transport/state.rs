// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The transport's part of a session ([`TransportState`]): its links, the ports it listens on and
//! the groups it joined, and the reads and refusals that touch nothing else of the session. What a
//! link coming up or going does to the session's tables, its replay and its watchers is the
//! session's to carry out, with the values these answer ([`FaceStep`]).
//!
//! The session's own records of a face and of a group are its engine's; the transport reads them
//! through [`FaceRecord`], [`TransportSession`] and [`GroupRecord`], named together by
//! [`TransportFaces`]. What the engine listens on, joins, answers and reports is the engine's
//! features of the same names, which it forwards to this crate.

use core::mem::MaybeUninit;
use core::ptr::NonNull;

use wz_runtime_core::TimeSource;
use wz_session_core::bounded::SeqsGrow;
#[cfg(feature = "group")]
use wz_session_core::group_locator::{parse_group_locator, GroupLocator};
use wz_session_core::link::SessionRuntime;
#[cfg(feature = "link-admission")]
use wz_session_core::link_admission::LinkAdmission;
#[cfg(feature = "link-settings")]
use wz_session_core::link_settings::{LinkCarrier, LinkSettings, LinkStatements};
use wz_session_core::placed::PlacedRef;
#[cfg(all(feature = "queryable", feature = "group"))]
use wz_session_core::response_sink::ResponseSink;
use wz_session_core::session_actions::{LinkState, SessionCore, SessionLinkActions};
use wz_session_core::session_init_params::SessionInitParams;
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::session_zid::SessionZid;
#[cfg(feature = "key-wire-forms")]
use wz_session_core::shared_key_ids::LinkKeyForms;
#[cfg(any(
    feature = "transport-qos",
    feature = "transport-lowlatency",
    feature = "transport-compression",
    feature = "transport-shm"
))]
use wz_session_core::transport_mode::SessionOffer;

#[cfg(feature = "group")]
use super::{GroupHalves, GroupRecord};
use super::{LinkCalls, TransportSession};
use crate::dial::Begun;
#[cfg(feature = "listen")]
use crate::faces::Accepted;
use crate::faces::{
    DialAnswer, DialEndpoint, EndpointTexts, FaceId, FacePlaces, FaceRead, FaceRecord, IdleWait,
    LinkSupervisor, RowsLent, WaitRoom, WaitedFaces,
};
#[cfg(feature = "group")]
use crate::group_transport::SplitGroup;
use crate::link_cells::{CellOwner, CellRef, OneTask, PlacedHalves};
#[cfg(feature = "listen")]
use crate::locator_text::parse_listen_locator;
use crate::reassembly_rx::{
    ChainStore, SessionReassembly, SESSION_CHAIN_CAP, SESSION_REASSEMBLY_SLOTS,
};
use crate::session_drive::{
    place_session_with_router, DynLink, LinkReadiness, LinkWait, OpenedLink, PumpFields,
    SessionDatagramLink, SessionDriveConfig, SessionLinks, SessionPump, SessionRole, SharedPump,
    WaitOn,
};
use crate::session_runtime::{CoopActions, EntropyCount, RowCell, SessionEntropy, SessionHandle};
use crate::stream_link::DialPeer;
use crate::sync::LockKind;
use crate::{ClockSource, CoopLocalSet, CoopRuntime, CoopTime};
use wz_runtime_core::error::SpawnRefusal;
use wz_session_core::chain_staging::ChainStaging;
use wz_session_core::due_word::DueLend;
use wz_session_core::link_life::{Effects, LinkRole};
use wz_session_core::reassembly_dispatch::ChainPeers;
use wz_session_core::row_link::RowGate;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::transport_refusal::{EndpointAt, EndpointRefusal, Refusal, TransportRefusal};

/// The runtime of a link's session over the transport of `T`, read under the lock type of the
/// values it lends the session and as sending through the type of its link's sink.
type LinkRuntime<T> =
    CoopRuntime<<T as TransportFaces>::Clock, SinkOf<T>, <T as TransportFaces>::Lock>;

/// The type the actions of a link's session over the network of `T` send through the link as: the
/// stack's own type where its set of links is closed, the driver's trait where it is open
/// (`SharedPump::Sink`).
type SinkOf<T> = <PumpOf<T> as SharedPump<CountOf<T>>>::Sink;

/// The word a link's due lies in, over the transport of `T` (`wz_session_core::due_word`); a
/// row's gate on its link keeps its generation in a word of the same kind.
pub type DueWordOf<T> = <<T as TransportFaces>::Lock as LockKind>::Word;

/// Where the actions of a link's session over the transport of `T` reach the link.
type LinkPlaceOf<T> = <LinkRuntime<T> as SessionRuntime>::LinkPlace;

/// What the pump of a link's session over the transport of `T` is built of, reading the link
/// through `P` and sending through the type of the link's sink.
pub type LinkFields<T, P> =
    PumpFields<<T as TransportFaces>::Clock, P, SinkOf<T>, <T as TransportFaces>::Lock>;

/// The session of a link over the transport of `T` whose pump its owner holds and steps itself
/// ([`TransportState::place_link`]): it stages its fragments in what the engine names
/// ([`TransportFaces::LinkStage`]).
pub type LinkPump<T, P> = SessionPump<
    <T as TransportFaces>::Clock,
    P,
    SinkOf<T>,
    <T as TransportFaces>::LinkStage,
    <T as TransportFaces>::Lock,
>;

/// The handle on the actions of a link's session over the transport of `T`.
type LinkHandle<T> =
    SessionHandle<<T as TransportFaces>::Clock, SinkOf<T>, <T as TransportFaces>::Lock>;

/// The session's clock over the transport of `T`.
type LinkTime<T> = CoopTime<<T as TransportFaces>::Clock>;

/// A connection taken from a port the session listens on: its link, the endpoint the port is
/// stated for, and the port's row in the list the session listens on.
#[cfg(feature = "listen")]
pub type AcceptedOf<T> = (OpenedOf<T>, Option<DialEndpoint>, usize);

/// What a face's row keeps of the session of a link over the transport of `T` it places itself
/// ([`PumpPlace::session`]).
pub type RowSessionOf<T> = RowSession<LinkRuntime<T>, LinkTime<T>>;

/// The session of a link as its owner's row keeps it: the cell of the link's actions, and apart
/// from it the session's kernel the actions reach by a reference that counts nothing
/// (`TransportState::place_actions`). Dropped whole, the two go in the order they are declared,
/// the cell first, whose actions' drop reaches no kernel. The kernel of a face a second link
/// joins is held by both links' actions and may outlive the cell of the link the face came up on,
/// so with `transport-multilink` the two are dropped apart as well (`RowSession::drop_cell`,
/// `RowSession::drop_kernel`).
pub struct RowSession<R: SessionRuntime, T: TimeSource> {
    cell: ActionsCell<R, T>,
    kernel: SessionCore<R, T>,
}

/// What the cell of a link's actions holds: the actions, and beside them the link's own state,
/// which the actions reach by a reference that counts nothing, as they reach the session's kernel
/// beside the cell ([`RowSession`]). The cell's drop drops the two in the order they are
/// declared, the actions first, whose drop reaches no half.
pub struct ActionsCell<R: SessionRuntime, T: TimeSource> {
    actions: SessionLinkActions<R, T>,
    link: LinkState<R>,
    /// The actions reach `link`, a field of this same value, by a reference that counts nothing:
    /// the value is written in its place and never moved, and a borrow of it as a whole, its
    /// drop's, must not take that field from the reference.
    _pinned: core::marker::PhantomPinned,
}

/// The owner of a link over the network of `T`, as its stack hands it to the session's sink.
type OwnerOf<T> = CellOwner<SinkOf<T>, CountOf<T>>;

/// How the handles on the parts of a link over the transport of `T` are counted: as the lock kind
/// of the values its session is lent counts them (`LockKind::LinkCount`).
type CountOf<T> = <<T as TransportFaces>::Lock as LockKind>::LinkCount;

/// How the handles on what the links over the transport of `T` share are counted (the session's
/// entropy): as the lock kind counts them (`LockKind::SharedCount`).
type SharedOf<T> = <<T as TransportFaces>::Lock as LockKind>::SharedCount;

/// The type the shared handle on a link over the network of `T` reads it as: the stack's own type
/// where its set of links is closed, the link's trait where it is open (`SharedPump::Link`).
pub type StackLinkOf<T> =
    <<<T as TransportFaces>::Links as SessionLinks<CountOf<T>>>::Pump as SharedPump<
        CountOf<T>,
    >>::Link;

/// The shared reference on the link a session over the transport of `T` reads by: what the pump
/// of a link no gate holds back reads.
pub type LinkOf<T> = HandleOn<T, StackLinkOf<T>>;

/// A reference on a link over the transport of `T` read as `X`, read while the link's owner lives.
pub type HandleOn<T, X> = CellRef<X, CountOf<T>>;

/// What a session's transport is made of: the session's clock, the network its links are opened
/// on, and the engine's records of the session's half of a link, of a face and of a group it
/// joined (`group`), each group at a place of the face table whose kind is a group's, holding no
/// face record.
pub trait TransportFaces {
    /// The clock the session's links run on.
    type Clock: ClockSource + 'static;
    /// How the session's runtime locks the values it lends each link's session; the actions of
    /// each link hold their halves beside them, in their own cell (`PlacedHalves`).
    type Lock: LockKind<Halves = PlacedHalves>;
    /// The network the session's links, ports and groups are opened on.
    type Links: SessionLinks<<Self::Lock as LockKind>::LinkCount> + 'static;
    /// The session's half of one link, whose actions send through the link as the type its stack's
    /// pump names (`SharedPump::Sink`).
    type Session: TransportSession<
        Self::Clock,
        Self::Lock,
        <<Self::Links as SessionLinks<<Self::Lock as LockKind>::LinkCount>>::Pump as SharedPump<
            <Self::Lock as LockKind>::LinkCount,
        >>::Sink,
    >;
    /// The engine's record of one face.
    type Face: FaceRecord<
        <Self::Lock as LockKind>::LinkCount,
        Pump = <Self::Links as SessionLinks<<Self::Lock as LockKind>::LinkCount>>::Pump,
        Dial = <Self::Links as SessionLinks<<Self::Lock as LockKind>::LinkCount>>::Dial,
    >;
    /// The table the engine keeps its faces in by their places: one face alone for a session that
    /// only dials, a place for each face for one that takes faces beside it; each place holds the
    /// dial under way of its face.
    type Places: FacePlaces<
        Self::Face,
        <Self::Lock as LockKind>::LinkCount,
        Dial = <Self::Links as SessionLinks<<Self::Lock as LockKind>::LinkCount>>::Dial,
    >;
    /// The engine's record of one group the session joined (`group`): the transport keeps none,
    /// and is handed the groups to read by its caller, which keeps them in a table of its own.
    #[cfg(feature = "group")]
    type Group: GroupRecord + 'static;
    /// Whose chains a reassembly Router of the session holds: the peers of the several links that
    /// share one Router, each chain keyed by its peer, or the one peer of the one link a Router
    /// serves, each chain keyed by its channel alone. The engine composes the links with their
    /// Routers, so it says which.
    type Peers: ChainPeers + 'static;
    /// The Router as the transport holds it ([`TransportState::router`]): the session's one
    /// Router, or nothing where the session keeps its Router apart from its state, beside the
    /// pump of the one link it steps itself, so that a receive that lends the Router does so with
    /// nothing of the session's state held.
    type Router: TransportRouter;
    /// What the receive of a link its owner steps itself stages its fragments in, made with its
    /// pump ([`PumpPlace::stage`]): the Router of the face the link serves, lent through a place
    /// of the face's (`wz_session_core::unicast_rx::RouterLend`), or the link's own buffers, one
    /// for each reliability, in zenoh-pico's shape
    /// (`wz_session_core::face_rejoin::FaceRejoin`), which the receive holds as its own.
    type LinkStage: wz_session_core::unicast_rx::RxReassembly
        + crate::session_drive::MakeRouter<Self::LinkStage>
        + 'static;
    /// The storage of the transport's own rows, the texts of the session's endpoints, the rows of
    /// its ports (`crate::faces::ListenRows`) and the buffers its reassembly chains stage into:
    /// the rows and the table its open lent, or, where the session's tables take their memory on
    /// use, rows of the allocator counted to the endpoints it names and taken at the first text
    /// written, and a buffer of each chain's own taken at its first fragment ([`ChainStore`]).
    type Policy: SeqsGrow + ChainStore;
}

/// The Router a transport holds of its session ([`TransportFaces::Router`]): what the transport
/// asks of it as a link is lost.
pub trait TransportRouter {
    /// End the chains the peer `zid` has under way.
    fn abort_peer_chains(&mut self, zid: &[u8]);
}

impl<P, S> TransportRouter for SessionReassembly<P, S>
where
    P: ChainPeers,
    S: ChainStaging<SESSION_REASSEMBLY_SLOTS, SESSION_CHAIN_CAP>,
{
    fn abort_peer_chains(&mut self, zid: &[u8]) {
        // The count of the chains ended is the Router's own record, read by no caller here.
        let _ended = self.abort_peer(zid);
    }
}

/// A transport whose session keeps its Router apart holds none, and ends no chain of it: the
/// holder of the Router ends a lost peer's chains itself.
impl TransportRouter for () {
    fn abort_peer_chains(&mut self, _zid: &[u8]) {}
}

/// The engine's record of a group the session over the transport of `T` joined (`group`).
#[cfg(feature = "group")]
pub type GroupOf<T> = <T as TransportFaces>::Group;

/// A dial under way over the network of `T`.
type DialOf<T> = <<T as TransportFaces>::Links as SessionLinks<CountOf<T>>>::Dial;

/// The session's table of its faces, each place holding the face's record beside its row, which
/// the supervisor and the transport are handed to read a face by its place.
pub type FaceRowsOf<T> = <T as TransportFaces>::Places;
/// The transport of a group the network of `T` joins (`SessionLinks::Group`).
#[cfg(feature = "group")]
pub type GroupTransportOf<T> = <<T as TransportFaces>::Links as SessionLinks<CountOf<T>>>::Group;
/// What the drive loop pumps for a link over the network of `T`.
type PumpOf<T> = <<T as TransportFaces>::Links as SessionLinks<CountOf<T>>>::Pump;
/// A link over the network of `T` that opened, as its session is made of it.
type OpenedOf<T> = OpenedLink<PumpOf<T>, CountOf<T>>;
/// What a dial over the network of `T` answered: the link it made, the refusal, or `None` while
/// it is under way.
type AnswerOf<T> = DialAnswer<PumpOf<T>, CountOf<T>>;

/// A group endpoint read into what its joins are opened from, once, at the session's open
/// ([`TransportState::plan_group`]): the endpoint as written, whose text the group's fields are
/// views of, so the plan is the group's one copy of it, and the statement made for it
/// (`link-settings`), so no join of the group reads its text again.
#[cfg(feature = "group")]
#[derive(Debug, Clone)]
pub struct GroupPlan {
    locator: GroupLocator,
    /// What the session states of the group beside its endpoint, which its joins carry.
    options: crate::group_transport::GroupOptions,
    #[cfg(feature = "link-settings")]
    stated: Option<LinkSettings>,
}

#[cfg(feature = "group")]
impl GroupPlan {
    /// The group's endpoint, read: its text as written is [`GroupLocator::endpoint`].
    pub fn locator(&self) -> &GroupLocator {
        &self.locator
    }

    /// The statement made for the group's endpoint, `None` where none was.
    #[cfg(feature = "link-settings")]
    pub fn stated(&self) -> Option<LinkSettings> {
        self.stated
    }
}

/// The transport of a session over the faces of [`crate::faces`]: the session's links and what
/// their handshakes and receives are handed. What a link coming up or going does to the session's
/// tables, its replay and its watchers is the session's to carry out, with the values this
/// answers.
pub struct TransportState<T: TransportFaces> {
    /// The session's faces, each at the place the session's tables name it by for as long as it
    /// is held, the dial role's at the first, which is never taken out, over the network their
    /// links are opened on: the faces' links, the dials
    /// under way, the ports listened on and a read's waits are the driver's
    /// (`wz_runtime_coop::faces`). What is declared is declared over each face, and a get is
    /// asked of each.
    pub links: LinkSupervisor<T::Links, T::Face, CountOf<T>, T::Policy>,
    /// The texts of the endpoints the session dials and listens on, written once when it opened
    /// into rows of the transport's storage (`TransportFaces::Policy`): a dial and a port name
    /// their endpoint by its row, and the config's copies went with the open.
    pub endpoints: EndpointTexts<T::Policy>,
    /// The zid in its wire form, which every handshake of the session announces.
    pub wire_zid: SessionZid,
    /// The session's say on a link to a node it holds a link to, asked while the link's handshake
    /// runs (`install_placed_link_admission`, `link-admission`): a handle of the admission the
    /// engine owns, which it drops after every link's actions and task.
    #[cfg(feature = "link-admission")]
    pub admission: PlacedRef<dyn LinkAdmission>,
    /// The key-wire form of each link the session opens: the session's, and the one stated for an
    /// endpoint apart from it (`key-wire-forms`).
    #[cfg(feature = "key-wire-forms")]
    pub key_forms: LinkKeyForms,
    /// What a link the session opens states apart from the session's, by the endpoint it was
    /// dialled to, taken on or joined on: its width and its first sequence number
    /// (`link-settings`).
    #[cfg(feature = "link-settings")]
    pub link_settings: LinkStatements,
    /// The capabilities every link the session dials or takes offers in its handshake, staged on
    /// the link's actions before it sends or reads anything (`transport-qos`,
    /// `transport-lowlatency`, `transport-compression`, `transport-shm`).
    #[cfg(any(
        feature = "transport-qos",
        feature = "transport-lowlatency",
        feature = "transport-compression",
        feature = "transport-shm"
    ))]
    pub offer: SessionOffer,
    /// The user-password authentication every link the session dials presents and every link it
    /// takes asks of its peer, `None` for none, a fresh dispatch on each link's actions before it
    /// sends or reads anything (`auth-usrpwd`).
    #[cfg(feature = "auth-usrpwd")]
    pub usrpwd: Option<crate::auth::UsrPwdAuth>,
    /// The public-key authentication every link the session dials or takes runs with its peer,
    /// `None` for none, a fresh method on each link's actions before it sends or reads anything
    /// (`auth-pubkey`).
    #[cfg(feature = "auth-pubkey")]
    pub pubkey: Option<crate::auth::PubKeyAuth>,
    /// The levels each link the session dials or takes announces on its Init in place of the
    /// session's own: the request-id resolution in the parameters its handshake reads, the patch
    /// level on the InitSyn of a link it dials, before it sends anything (`handshake-offer`).
    #[cfg(feature = "handshake-offer")]
    pub handshake_offer: wz_session_core::handshake_axes::HandshakeOffer,
    /// How the node the session is keeps its south apart, which each link the session dials or
    /// takes is told before it sends or reads anything, so its Open announces the bound the
    /// partition gives its peer (`south-bound`). The node's router places the face by the same
    /// partition, so the two cannot place one remote differently.
    #[cfg(feature = "south-bound")]
    pub south: wz_session_core::region_partition::SouthPartition,
    /// The multilink extension every link the session dials or takes runs with its peer, `None`
    /// for a session that holds one link to a peer, upstream's default, whose links run none: a
    /// fresh dispatch on each link's actions before it sends or reads anything
    /// (`transport-multilink`).
    #[cfg(feature = "transport-multilink")]
    pub peer_links: Option<crate::peer_links::PeerLinks>,
    /// The challenge of the shared memory every link the session dials or takes offers, `None`
    /// for a session that offers none: the session's one auth segment, which a peer maps to prove
    /// it reads this host's memory, a clone of it on each link's actions before it sends or reads
    /// anything, so every link leases its handoff counters from the one segment, as upstream's
    /// transport manager holds one for all of its links (`transport-shm`).
    #[cfg(feature = "transport-shm")]
    pub shm: Option<wz_shm_host::shm_auth_segment::PosixShmAuthenticator>,
    /// The one reassembly Router of the session, which its links share: its chains are keyed by
    /// their peers where its links are several peers' (`TransportFaces::Peers`), and staged in
    /// the session's buffers for them, each claimed by a chain while it is open, lent from the
    /// arena (`ArenaPlan::reassembly`). The session sweeps it and ends a lost peer's chains; its
    /// links' receives reach it only while it is lent to them
    /// (`wz_session_core::unicast_rx::RouterLend::lend_for`). None where the session keeps it
    /// apart ([`TransportFaces::Router`]): beside the one link it steps itself, or, where no
    /// Router is linked, in each link's own buffers ([`TransportFaces::LinkStage`]).
    pub router: T::Router,
}

/// What a step reads of a face and what its life makes of it ([`TransportState::face_step`]): the
/// face's role and what the session does about its link, and no more, so a step that leaves a face
/// as it is moves a few words. The answer of a dial, and the endpoint it dialled, are written where
/// the step asked for them.
pub struct FaceStep {
    /// Which face it is.
    pub role: LinkRole,
    /// What the session does about the face's link, in the order [`Effects`] names.
    pub effects: Effects,
}

/// What the making of a link's session is handed beside the link ([`TransportState::place_wire`]):
/// the parameters the session opens it with, and what it borrows of the session's driver (the set
/// whose runtime the session runs on, its source of entropy, its clock and the deadlines of its
/// handshake).
pub struct WireMaking<'a, C: ClockSource + 'static, N: EntropyCount = OneTask> {
    /// The parameters the link's session is opened with.
    pub params: SessionInitParams,
    /// The set whose runtime the link's session runs on.
    pub local: &'a CoopLocalSet<C>,
    /// The session's one source of entropy, which every link's handshake draws from.
    pub entropy: &'a mut SessionEntropy<N>,
    /// The session's clock.
    pub clock: &'a CoopTime<C>,
    /// The deadlines of the link's handshake.
    pub timeouts: SessionTimeouts,
}

/// What a link the session places itself is opened as ([`TransportState::place_wire`]): the
/// face it serves, the role of its handshake, the endpoint it was dialled to or taken on, and the
/// node it was dialled for.
pub struct OpenedAs<'e> {
    /// The face the link serves.
    pub face: FaceId,
    /// The role of the link's handshake.
    pub role: SessionRole,
    /// The endpoint the link was dialled to or taken on, when it was dialled from the session's.
    pub endpoint: Option<&'e DialEndpoint>,
    /// The node the link was dialled for, whose zid its InitAck must carry, or the link closes
    /// before its Open, as upstream's dial of a node it found
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    /// `// Check if the expected_zid matches the peer's ZID`); `None` for a link dialled for no
    /// node, and for one taken on a port.
    pub node: Option<crate::faces::NodeZid>,
}

/// Where the session of a link its owner steps itself is built ([`TransportState::place_wire`]).
pub struct PumpPlace<'p, T: TransportFaces> {
    /// The place the pump is built in, which its owner drops it in.
    pub place: &'p mut MaybeUninit<LinkPump<T, LinkOf<T>>>,
    /// What the pump's receive stages its fragments in ([`TransportFaces::LinkStage`]): where it
    /// looks for the Router its owner lends it for each step, a place of the face the link serves,
    /// which no other face's pump looks in, so a pump reaches its own face's Router alone while
    /// another thread steps another face's; or the link's own buffers, written in the pump.
    pub stage: T::LinkStage,
    /// The word of the owner's row the link keeps its due in, where the owner reads its links'
    /// dues from its rows for its one wait (`wz_session_core::due_word`); `None`, the link's own.
    pub due: Option<DueLend<DueWordOf<T>>>,
    /// The gate of the owner's row the link is placed in, which every send of the link's session
    /// resolves through and which the owner retires before it lets the link's bytes go
    /// ([`PlacedWire::held`]).
    pub gate: &'p RowGate<DueWordOf<T>>,
    /// The place in the owner's row the link's session is written in, its actions with the link's
    /// state and the session's kernel ([`RowSession`]), holding nothing: every handle on the
    /// actions is a reference into it that counts nothing ([`CoopActions`]), and the owner drops
    /// the value there once it let go of every holder of one, keeping the place unmoved until then.
    pub session: NonNull<RowSessionOf<T>>,
}

/// Where a link's making places its actions and the gate its sends resolve the link through, in
/// its owner's row ([`PumpPlace`], [`TransportState::place_actions`]): the word the link keeps
/// its due in (`None`, its own), the place its session is written in and the row's gate.
struct RowLend<'g, T: TransportFaces> {
    due: Option<DueLend<DueWordOf<T>>>,
    session: NonNull<RowSessionOf<T>>,
    gate: &'g RowGate<DueWordOf<T>>,
}

/// The actions a link's making placed ([`TransportState::place_actions`]): the handle on them and
/// the link's owner with the gate's place on it.
struct PlacedActions<T: TransportFaces> {
    actions: LinkHandle<T>,
    held: HeldOf<T>,
}

/// Write at `at` the actions of a link over the transport of `T` that send through `place`,
/// opened with `params` on `clock`, and beside them the two halves they hold, the link's due kept
/// in its owner's row where `due` lends one.
///
/// # Safety
/// `at` is the place of a whole [`RowSession`], aligned and holding nothing, which stays where
/// it lies and whose values are dropped only once every handle on the actions is let go of: the
/// halves are written whole before the handles on them are made, the handles are kept by the
/// actions alone, and the place neither moves nor drops the halves while a handle on the actions
/// lives, the actions dropped before them.
// Always inlined: its one caller held these values in its own frame.
#[inline(always)]
unsafe fn write_actions<T: TransportFaces>(
    at: *mut RowSessionOf<T>,
    place: LinkPlaceOf<T>,
    params: SessionInitParams,
    clock: LinkTime<T>,
    due: Option<DueLend<DueWordOf<T>>>,
) {
    // SAFETY: `at` is the place of a whole session's value, aligned and holding nothing (the
    // caller's), so its fields, and the cell's, are places of their types, apart and holding
    // nothing.
    unsafe {
        let cell = core::ptr::addr_of_mut!((*at).cell);
        let kernel = core::ptr::addr_of_mut!((*at).kernel);
        core::ptr::addr_of_mut!((*cell)._pinned).write(core::marker::PhantomPinned);
        let link = core::ptr::addr_of_mut!((*cell).link);
        let Ok(actions) = SessionLinkActions::<LinkRuntime<T>, LinkTime<T>>::build_placed(
            place,
            params,
            clock,
            |halves| {
                // The link keeps its due in its owner's row where the owner lends one.
                let halves = match due {
                    Some(due) => halves.lend_due(due),
                    None => halves,
                };
                halves.write(link, kernel);
                Ok::<_, core::convert::Infallible>((
                    PlacedRef::of_place(NonNull::new_unchecked(link)),
                    PlacedRef::of_place(NonNull::new_unchecked(kernel)),
                ))
            },
        );
        core::ptr::addr_of_mut!((*cell).actions).write(actions);
    }
}

/// The body of [`super::bind_kernel`], which writes the fields of a session's row.
///
/// # Safety
/// As [`super::bind_kernel`].
#[cfg(feature = "transport-multilink")]
pub(super) unsafe fn bind_kernel<T: TransportFaces>(
    at: NonNull<RowSessionOf<T>>,
    face: NonNull<RowSessionOf<T>>,
) {
    // SAFETY: the caller's contract: the cell at `at` is whole, so its actions' field is a
    // place of its type, written with no reader of it, and `face`'s kernel stays.
    unsafe {
        let kernel = NonNull::new_unchecked(core::ptr::addr_of_mut!((*face.as_ptr()).kernel));
        core::ptr::addr_of_mut!((*at.as_ptr()).cell.actions.core)
            .write(PlacedRef::of_place(kernel));
    }
}

/// A session's halves reached apart, by the face a second link joins: the link's actions bound to
/// the face's kernel, and each half dropped when its last holder goes.
#[cfg(feature = "transport-multilink")]
impl<R: SessionRuntime, T: TimeSource> RowSession<R, T> {
    /// The actions of the session at `at`.
    ///
    /// # Safety
    /// `at` holds a whole cell, which stays while the borrow lives.
    pub unsafe fn actions<'a>(at: NonNull<Self>) -> &'a SessionLinkActions<R, T> {
        // SAFETY: the caller's contract.
        unsafe { &*core::ptr::addr_of!((*at.as_ptr()).cell.actions) }
    }

    /// Drop the cell of the session at `at`, its actions and the link's state, and leave its
    /// kernel where it lies.
    ///
    /// # Safety
    /// `at` holds a whole cell, which nothing reaches after this.
    pub unsafe fn drop_cell(at: NonNull<Self>) {
        // SAFETY: the caller's contract.
        unsafe { core::ptr::drop_in_place(core::ptr::addr_of_mut!((*at.as_ptr()).cell)) };
    }

    /// Drop the kernel of the session at `at`.
    ///
    /// # Safety
    /// `at` holds a whole kernel, which no actions hold any more and nothing reaches after this.
    pub unsafe fn drop_kernel(at: NonNull<Self>) {
        // SAFETY: the caller's contract.
        unsafe { core::ptr::drop_in_place(core::ptr::addr_of_mut!((*at.as_ptr()).kernel)) };
    }
}

/// The session a link's making wrote in its owner's row (`RowLend::session`), dropped there if
/// the making is refused after it, so the row's place holds nothing again. Declared before what
/// the making builds, it goes after every handle on the actions made on the way.
struct RowWritten<T: TransportFaces>(Option<NonNull<RowSessionOf<T>>>);

impl<T: TransportFaces> RowWritten<T> {
    /// The making is whole: what it wrote stays, the owner's to drop.
    fn keep(mut self) {
        self.0 = None;
    }
}

impl<T: TransportFaces> Drop for RowWritten<T> {
    fn drop(&mut self) {
        if let Some(at) = self.0.take() {
            // SAFETY: the place holds the value the making wrote, which nothing else drops, and
            // every handle on its actions made on the way is gone: they were declared after this.
            unsafe { core::ptr::drop_in_place(at.as_ptr()) };
        }
    }
}

/// A link whose session its owner steps itself, made ([`TransportState::place_wire`]): what its
/// face's place keeps of it, what the session hands its reads to, and the pump, in its place.
pub struct PlacedWire<
    'p,
    T: TransportFaces,
    K: LinkCalls<T::Clock, T::Lock, StackLinkOf<T>, SinkOf<T>>,
> {
    /// The session's half of the link.
    pub session: K::Session,
    /// The facts of the link the face's place reads, by a reference on the link that counts
    /// nothing: read while the link's owner lives ([`Self::held`]).
    pub facts: HandleOn<T, dyn LinkReadiness>,
    /// What the owner waits on for the link's input, when its stack gives one, read off the link
    /// without the gates ([`SessionDatagramLink::input_wait`]).
    pub input_wait: Option<WaitOn>,
    /// What the owner waits on for room on the link, as [`Self::input_wait`].
    pub room_wait: Option<WaitOn>,
    /// What the owner hands each step of the pump.
    pub dispatch: K::Dispatch,
    /// The pump, in its place.
    pub pump: &'p mut LinkPump<T, LinkOf<T>>,
    /// The cell the link lies in, where the link was placed in the owner's row
    /// ([`PumpPlace::gate`]): the owner keeps it until no send holds the link, and lets the link's
    /// bytes go with it, its drop retiring the gate first. `None` where the actions keep the cell.
    pub held: Option<HeldOf<T>>,
}

/// The cell of a link over the transport of `T` its owner keeps beside its row ([`RowCell`]).
pub type HeldOf<T> = RowCell<SinkOf<T>, CountOf<T>, DueWordOf<T>>;

/// What the making of a link's session builds before the session runs
/// ([`TransportState::build_wire`]), by the session's calls `K`: its pump reads the link as the
/// type the gates read it as (`LinkCalls::Link`).
struct WireBuilt<T: TransportFaces, K: LinkCalls<T::Clock, T::Lock, StackLinkOf<T>, SinkOf<T>>> {
    fields: LinkFields<T, HandleOn<T, K::Link>>,
    dispatch: K::Dispatch,
    session: K::Session,
    link: HandleOn<T, K::Link>,
    input_wait: Option<WaitOn>,
    room_wait: Option<WaitOn>,
    held: HeldOf<T>,
}

impl<T: TransportFaces> TransportState<T> {
    /// The dial role's face, which the session holds for its whole life: the first of the faces,
    /// placed by the open, so `None` is a session no open made.
    pub fn dial<'a>(&self, faces: &'a FaceRowsOf<T>) -> Option<&'a T::Face> {
        faces.face(0)
    }

    /// The face of the least id past `after` (any, for none) whose link is up, when `remote`:
    /// how a get walks the faces it asks one at a time, taking the session's lock for each and
    /// keeping no list of them. A face that comes up during the walk with a greater id is asked
    /// too, and one that goes is not.
    #[cfg(feature = "query")]
    pub fn next_up_face(
        &self,
        rows: &FaceRowsOf<T>,
        remote: bool,
        after: Option<FaceId>,
    ) -> Option<FaceId> {
        if !remote {
            return None;
        }
        rows.placed()
            .filter(|(_, place)| place.face.up(place.row).is_some())
            .filter_map(|(_, place)| place.face.id(place.row))
            .filter(|id| match after {
                Some(after) => *id > after,
                None => true,
            })
            .min()
    }

    /// The group of the least id past `after` (any, for none) the session asks queries of
    /// (`GroupDeclarations::asks_queries`), when `remote`: how a get walks its groups as it walks
    /// its faces ([`Self::next_up_face`]).
    #[cfg(all(feature = "query", feature = "group"))]
    pub fn next_group_to_ask<'g>(
        groups: impl IntoIterator<Item = &'g GroupOf<T>>,
        remote: bool,
        after: Option<FaceId>,
    ) -> Option<FaceId> {
        if !remote {
            return None;
        }
        groups
            .into_iter()
            .filter(|group| group.asks_queries())
            .map(GroupRecord::id)
            .filter(|id| match after {
                Some(after) => *id > after,
                None => true,
            })
            .min()
    }

    /// The sink an answer to a query that came in on a group under `generation` goes through,
    /// while the group's session runs. A query that came in on a link is answered over that link,
    /// which the session finds by its own record of the face.
    #[cfg(all(feature = "queryable", feature = "group"))]
    pub fn group_answer_sink<'g>(
        groups: impl IntoIterator<Item = &'g GroupOf<T>>,
        generation: u64,
    ) -> Option<&'g dyn ResponseSink> {
        groups
            .into_iter()
            .find_map(|group| group.answer_sink(generation))
    }

    /// Begin a dial of `peer`'s endpoint, which the network answers later: of the address it names,
    /// or of a host it names at the addresses the network resolves it to, the one dial of every
    /// endpoint ([`LinkSupervisor::begin_dial`]). Refused with why when the endpoint does not
    /// parse, names a host no dial of a name reaches over these links, or the network refuses the
    /// dial at once; the caller, which knows which endpoint it handed, names it.
    // Always inlined: the dial role and a face added by the program each begin a dial, in the one
    // cold body of the faces' dial, which writes each refusal into its answer once.
    #[inline(always)]
    pub fn begin_dial(&self, peer: DialPeer<'_>) -> Result<Begun<DialOf<T>>, Refusal> {
        // Over the stack its endpoint states, where the links hold more than one
        // (`link-settings`).
        #[cfg(feature = "link-settings")]
        {
            self.links
                .begin_dial_on(peer, self.carrier_of(peer.endpoint()))
        }
        #[cfg(not(feature = "link-settings"))]
        {
            self.links.begin_dial(peer)
        }
    }

    /// The actions of a link the session makes over `sink`, opened with `params` on `clock`, the
    /// two halves they hold (its own state and the session's kernel) and the gate every send of
    /// them resolves the link through, and what keeps the link while its session runs.
    ///
    /// The actions are written in the place the owner's row lends (`RowLend::session`), the
    /// kernel beside their cell, and sent through the row's gate. They reach the halves by
    /// references that count nothing, neither
    /// half is a value of a frame on the way to its place, and nothing on the link is counted: its
    /// owner is the hold, whose drop retires the gate before the link goes.
    /// With `link-admission`, under the session's policy of that name, the link has its place in
    /// the session's admission before its handshake runs, which asks it once the remote's zid is
    /// known: a second link to a node the session holds is refused there, with nothing declared
    /// over it by either end, and not closed after it came up. Without it, or with the policy off,
    /// no link is asked about, and each that ends its handshake is a face of its own.
    // Always inlined: its one caller held these values in its own frame.
    #[inline(always)]
    fn place_actions(
        &self,
        sink: OwnerOf<T>,
        params: SessionInitParams,
        clock: LinkTime<T>,
        role: SessionRole,
        row: RowLend<'_, T>,
    ) -> PlacedActions<T> {
        // A link is asked about only where the session admits its links: off, upstream's, each
        // link that ends its handshake is a face of its own.
        #[cfg(feature = "link-admission")]
        let admits = params.policy.link_admission();
        let RowLend { due, session, gate } = row;
        // SAFETY: the gate lies in the owner's row, which stays where it lies longer than
        // any link it holds; the link lies in the cell the hold keeps, whose drop retires
        // the gate before the bytes go, and which the owner lets go of only with every hold
        // of the link let go of (`PlacedWire::held`).
        let place = unsafe { gate.place(NonNull::from(&*sink)) };
        let at = session.as_ptr();
        // SAFETY: the row's place is aligned for a whole session's value and holds nothing
        // (`PumpPlace::session`), so the actions and their halves are written whole there; the
        // handle is a reference to their field, which the owner keeps where it lies, and drops,
        // only once every handle on the actions is let go of.
        let handle = unsafe {
            write_actions::<T>(at, place, params, clock, due);
            CoopActions::of_place(NonNull::new_unchecked(core::ptr::addr_of_mut!(
                (*at).cell.actions
            )))
        };
        let placed = PlacedActions {
            actions: handle,
            held: RowCell::new(place, sink),
        };
        #[cfg(feature = "link-admission")]
        if admits {
            placed.actions.install_placed_link_admission(
                self.admission,
                matches!(role, SessionRole::Initiator),
            );
        }
        #[cfg(not(feature = "link-admission"))]
        let _ = role;
        placed
    }

    /// The key-wire form of a link dialled to or taken on `endpoint`: the one stated for the
    /// endpoint apart from the session's, or the session's (`key-wire-forms`).
    #[cfg(feature = "key-wire-forms")]
    pub fn key_form_of(
        &self,
        endpoint: Option<&DialEndpoint>,
    ) -> wz_session_core::policy::KeyWireForm {
        self.key_forms
            .form_of(endpoint.map(|endpoint| endpoint.text(&self.endpoints)))
    }

    /// The offer of the link dialled to or taken on `endpoint`: the session's, with the QoS band
    /// and class the endpoint states (`prio`, `rel`) in place of the session's, on a session that
    /// offers the QoS transport (`session-extqos`). An endpoint that states neither gives a link
    /// that states neither, as upstream reads the metadata of the link's endpoint alone, and only
    /// where it offers QoS
    /// (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs` @ `let metadata = endpoint.metadata();`).
    #[cfg(feature = "session-extqos")]
    fn offer_of(&self, endpoint: Option<&DialEndpoint>) -> SessionOffer {
        use wz_session_core::transport_mode::TransportMode;
        let qos_link = match endpoint {
            Some(endpoint) if self.offer.mode == TransportMode::Qos => {
                let view = wz_session_core::endpoint::read_endpoint(endpoint.text(&self.endpoints));
                // Every endpoint a link is made on was read by the reader of its text first
                // (`crate::locator_text`), which refuses one whose values do not read.
                wz_session_core::extqos::qos_link_from_metadata(view.metadata)
                    .ok()
                    .flatten()
            }
            _ => None,
        };
        SessionOffer {
            qos_link,
            ..self.offer
        }
    }

    /// The statement of the link dialled to or taken on `endpoint` apart from the session's, when
    /// its endpoint has one (`link-settings`).
    #[cfg(feature = "link-settings")]
    pub fn link_settings_of(&self, endpoint: Option<&DialEndpoint>) -> Option<LinkSettings> {
        self.link_settings
            .of(endpoint.map(|endpoint| endpoint.text(&self.endpoints)))
    }

    /// The stack the link to `endpoint`, as the config writes it, rides: its statement's, or the
    /// config's where it has none (`link-settings`).
    #[cfg(feature = "link-settings")]
    fn carrier_of(&self, endpoint: &str) -> LinkCarrier {
        self.link_settings
            .of(Some(endpoint))
            .map_or(LinkCarrier::Config, |stated| stated.carrier)
    }

    /// The session of a link built in `place`, which its owner
    /// holds, steps itself and drops once no step of it is under way
    /// ([`place_session_with_router`]). Its receive stages its fragments in `stage`, written in
    /// the pump's field. `None` when it could not be written in its place.
    // Always inlined: its one caller holds these values in its own frame.
    #[inline(always)]
    pub fn place_link<'p, P>(
        &self,
        place: &'p mut MaybeUninit<LinkPump<T, P>>,
        runtime: CoopRuntime<T::Clock, SinkOf<T>, T::Lock>,
        fields: LinkFields<T, P>,
        stage: T::LinkStage,
    ) -> Option<&'p mut LinkPump<T, P>>
    where
        P: SessionDatagramLink + 'static,
    {
        place_session_with_router(place, runtime, fields, stage)
    }

    /// Read the group endpoint `endpoint` into the plan its joins are opened from
    /// ([`GroupPlan`]): the endpoint as written, the one copy of its text, read once for every
    /// stack (`parse_group_locator`), what the session states of the group beside it
    /// (`options`), and the statement made for it (`link-settings`). A member's
    /// link is reported by the endpoint the group was joined by, in a row of `GROUP_ROW_LEN` bytes,
    /// which holds the bound of every kind the build joins: the reading refuses an endpoint past
    /// its kind's bound before the group is joined, so no row of this engine is held on the heap.
    /// Refused with why; the caller, which knows which of the config's groups it handed, names it.
    #[cfg(feature = "group")]
    pub fn plan_group(
        &self,
        endpoint: &str,
        options: crate::group_transport::GroupOptions,
    ) -> Result<GroupPlan, Refusal> {
        let locator = parse_group_locator(endpoint).map_err(Refusal::GroupEndpoint)?;
        Ok(GroupPlan {
            locator,
            options,
            #[cfg(feature = "link-settings")]
            stated: self.link_settings.of(Some(endpoint)),
        })
    }

    /// Open the link of the group `plan` names, read once at the session's open
    /// ([`Self::plan_group`]): no join reads the endpoint's text again.
    #[cfg(feature = "group")]
    // Out of line: the opening of the stack's sockets is the stack's, one body however the
    // session's join that asks for them is built.
    #[inline(never)]
    pub fn open_group(
        &self,
        plan: &GroupPlan,
    ) -> Result<GroupHalves<GroupTransportOf<T>>, Refusal> {
        let endpoint = plan.locator.endpoint();
        // Over the stack its endpoint states, where the links hold more than one
        // (`link-settings`).
        #[cfg(feature = "link-settings")]
        let joined = self.links.links().open_group_on(
            endpoint,
            &plan.locator,
            plan.options,
            plan.stated
                .map_or(LinkCarrier::Config, |stated| stated.carrier),
        );
        #[cfg(not(feature = "link-settings"))]
        let joined = self
            .links
            .links()
            .open_group(endpoint, &plan.locator, plan.options);
        let mut transport = joined.map_err(Refusal::Link)?;
        // A group's session answers a member inside the read that delivered the ask, and a read
        // that held the transport its answer is sent on would refuse the answer: a stack's group
        // is joined with its two halves apart, as every stack of this engine gives them.
        let receive = transport
            .split_receive()
            .ok_or(Refusal::Link(LinkOpenError::Unsupported))?;
        Ok(GroupHalves { transport, receive })
    }

    /// End the chains the peer `peer` of a link that is lost has under way in the session's Router:
    /// the Router the session's links share would otherwise splice the fragments of the peer's
    /// next link onto them. A session that keeps its Router apart ends them where it keeps it.
    pub fn end_peer_chains(&mut self, peer: &SessionZid) {
        self.router.abort_peer_chains(peer.as_slice());
    }

    /// Whether the session holds a transport, as zenoh-pico's `_z_transport_get_common` finds
    /// one: a link that is up, a port it listens on (a peer's unicast transport stands before any
    /// peer comes; a port whose open is still under way does not listen yet), or a group it
    /// joined (a group whose join is still under way is not joined yet,
    /// `GroupRecord::joined`). A client whose router went away holds none until a dial of it
    /// succeeds again.
    pub fn holds_transport<#[cfg(feature = "group")] 'g>(
        &self,
        rows: &FaceRowsOf<T>,
        #[cfg(feature = "group")] groups: impl IntoIterator<Item = &'g GroupOf<T>>,
    ) -> bool {
        #[cfg(feature = "group")]
        if groups.into_iter().any(GroupRecord::joined) {
            return true;
        }
        #[cfg(feature = "listen")]
        if self.links.ports_listening() {
            return true;
        }
        rows.placed()
            .any(|(_, place)| place.face.up(place.row).is_some())
    }

    /// Whether the session holds any port: one that listens, one whose open is under way, or one
    /// to be listened on again.
    #[cfg(feature = "listen")]
    pub fn listens(&self) -> bool {
        self.links.listens()
    }

    /// Listen on every endpoint the config lists. [`TransportRefusal::Listen`] for the first that
    /// does not parse, that the network opens no listener for, or whose port is taken; a build
    /// without `listen` answers every endpoint so.
    pub fn listen_on_config(&mut self) -> Result<(), TransportRefusal> {
        #[cfg(feature = "listen")]
        for row in 0..self.endpoints.listens() {
            self.listen_row(row)?;
        }
        #[cfg(not(feature = "listen"))]
        if self.endpoints.listens() > 0 {
            return Err(TransportRefusal::Listen(EndpointRefusal::new(
                EndpointAt::Listen(0),
                Refusal::ListeningNotBuilt,
            )));
        }
        Ok(())
    }

    /// Listen on the endpoint the config lists in `row`: [`TransportRefusal::Listen`] when it
    /// does not parse, the network opens no listener for it, or its port is taken, nothing of it
    /// bound then.
    #[cfg(feature = "listen")]
    pub fn listen_row(&mut self, row: usize) -> Result<(), TransportRefusal> {
        let endpoint = self.endpoints.listen_text(row);
        let refused =
            |why| TransportRefusal::Listen(EndpointRefusal::new(EndpointAt::Listen(row), why));
        let at = parse_listen_locator(endpoint).map_err(|why| refused(Refusal::Locator(why)))?;
        // The key-wire form and the settings of a link taken on the port are the ones stated for
        // its endpoint (`key-wire-forms`, `link-settings`), which the port names by its row.
        #[cfg(any(feature = "key-wire-forms", feature = "link-settings"))]
        let named = Some(row);
        #[cfg(not(any(feature = "key-wire-forms", feature = "link-settings")))]
        let named = None;
        // Over the stack its endpoint states, where the links hold more than one.
        #[cfg(feature = "link-settings")]
        let listened = {
            let carrier = self.carrier_of(endpoint);
            self.links.listen_on(at, endpoint, row, named, carrier)
        };
        #[cfg(not(feature = "link-settings"))]
        let listened = self.links.listen(at, endpoint, row, named);
        listened.map_err(|why| refused(Refusal::Link(why)))
    }

    /// Whether the dial role's face has what an open waits for: its link is up, or it stands by
    /// for the node it reached, which another face holds (with `listen`), or the session goes on
    /// without it past its first walk (`UnicastLink::open_settled`).
    pub fn dial_settled(&self, rows: &FaceRowsOf<T>) -> bool {
        rows.place(0).is_some_and(|place| {
            place
                .face
                .life(place.row)
                .is_some_and(|life| life.open_settled())
        })
    }

    /// What became of the link of the face at `at`, numbered `id`, read off it at `now_us` with
    /// the face's role, and what the session does about it, which the face's life decides: the
    /// session carries it out, with the answer of a dial and the endpoint it dialled, written to
    /// `answer` and `dialled` when the dial answered ([`LinkSupervisor::read_face`]). A face past
    /// the table asks for nothing.
    // Always inlined: its one caller held these values in its own frame.
    #[inline(always)]
    pub fn face_step(
        &mut self,
        rows: &mut FaceRowsOf<T>,
        at: usize,
        id: FaceId,
        now_us: u64,
        answer: &mut AnswerOf<T>,
        dialled: &mut Option<DialEndpoint>,
    ) -> FaceStep {
        let FaceRead { role, input } =
            self.links
                .read_face(rows, at, id, now_us, answer, dialled, &self.endpoints);
        // The face is read out of line, so its role is a value here; a table of the dial role's
        // face alone holds no other role, which this step then knows when compiled.
        let role = <FaceRowsOf<T> as FacePlaces<T::Face, CountOf<T>>>::known_role(role);
        let effects = self
            .links
            .place_mut(rows, at)
            .and_then(|place| place.face.life_mut(place.row))
            .map_or(Effects::default(), |life| life.input(input, now_us));
        FaceStep { role, effects }
    }

    /// End the handshake of the face at `at` that is over, and say why: the Close this end staged
    /// for it, its task's end, or its deadline. Its task is told to stop, and ends in the session's next
    /// pass of its tasks; the link is let go of then by the caller.
    pub fn end_handshake(&self, faces: &FaceRowsOf<T>, at: usize) -> Refusal {
        let why = Refusal::from(self.links.handshake_end(faces, at));
        self.links.abort_link(faces, at);
        why
    }

    /// The session of the link `opened` as face `face`, in `role`, dialled to or taken on
    /// `endpoint` and opened with `making`'s parameters, built in `place`, which its owner holds
    /// and steps itself ([`Self::place_link`]): its actions placed with their
    /// halves in the owner's row and its pump behind the gates the session puts it behind
    /// (`calls`). What the session's tables keep of the link is the session's to do
    /// (`LinkCalls`). What the face's place keeps of the link, what the link's session hands its reads to, which the owner hands
    /// each step of the pump, and the pump. [`TransportRefusal::EntropyUnavailable`] when an
    /// acceptor's source is dry, since its binding would refuse every handshake;
    /// [`TransportRefusal::NoTask`] when the pump could not be built in its place.
    // Always inlined: its one caller is never inlined.
    #[inline(always)]
    pub fn place_wire<'p, K>(
        &self,
        calls: &mut K,
        opened: OpenedOf<T>,
        opened_as: OpenedAs<'_>,
        making: WireMaking<'_, T::Clock, SharedOf<T>>,
        place: PumpPlace<'p, T>,
    ) -> Result<PlacedWire<'p, T, K>, TransportRefusal>
    where
        K: LinkCalls<T::Clock, T::Lock, StackLinkOf<T>, SinkOf<T>, Link = StackLinkOf<T>>,
    {
        let runtime = making.local.runtime().retyped();
        let PumpPlace {
            place,
            stage,
            due,
            session,
            gate,
        } = place;
        let row = RowLend { due, session, gate };
        let mut written = RowWritten(None);
        let built = self.build_wire(calls, opened, opened_as, making, row, &mut written)?;
        let pump = self
            .place_link(place, runtime, built.fields, stage)
            .ok_or(TransportRefusal::NoTask(SpawnRefusal::NoTaskCell))?;
        written.keep();
        Ok(PlacedWire {
            session: built.session,
            facts: <K::Link as DynLink>::ref_into_facts(built.link),
            input_wait: built.input_wait,
            room_wait: built.room_wait,
            dispatch: built.dispatch,
            pump,
            held: Some(built.held),
        })
    }

    /// What [`Self::place_wire`] builds before the link's pump is placed: the link's actions and
    /// their halves placed in the owner's row, the session's tables told of the link, its pump
    /// behind the gates, and the parts the session's pump is built of.
    #[inline(always)]
    fn build_wire<K: LinkCalls<T::Clock, T::Lock, StackLinkOf<T>, SinkOf<T>>>(
        &self,
        calls: &mut K,
        opened: OpenedOf<T>,
        opened_as: OpenedAs<'_>,
        making: WireMaking<'_, T::Clock, SharedOf<T>>,
        row: RowLend<'_, T>,
        written: &mut RowWritten<T>,
    ) -> Result<WireBuilt<T, K>, TransportRefusal> {
        let OpenedAs {
            face,
            role,
            endpoint,
            node,
        } = opened_as;
        #[cfg(not(any(
            feature = "link-settings",
            feature = "key-wire-forms",
            feature = "session-extqos"
        )))]
        let _ = endpoint;
        // SAFETY: the pump goes to its owner's row, and the sink to the hold beside it, which
        // outlives every read of the pump (`PlacedWire::held`).
        let (sink, pump) = unsafe { opened.into_parts() };
        let WireMaking {
            params,
            local: _,
            entropy,
            clock,
            timeouts,
        } = making;
        // The link's actions and their halves lie in the place, and behind the gate, the owner's
        // row lends: a link made after the open takes no memory of the heap for them, and nothing
        // on the link is counted. What is written in the row goes again if the making is refused
        // after it.
        let at = row.session;
        // The width, batch, lease and keep-alive the link offers and the origin it announces,
        // where its endpoint states them apart from the session's (`link-settings`): the offers in
        // the parameters its handshake reads, the origin among its handshake's facts, read where
        // the Open's origin is decided. The open judged the batch at most the session's.
        #[cfg(feature = "link-settings")]
        let stated = self.link_settings_of(endpoint);
        #[cfg(feature = "link-settings")]
        let params = match stated {
            Some(stated) => SessionInitParams {
                seq_num_res: stated.width(params.seq_num_res),
                batch_size: stated.batch(params.batch_size),
                lease_ms: stated.lease(params.lease_ms),
                keep_alive: wz_session_core::session_init_params::KeepAliveConf {
                    per_lease: stated.keep_alive.unwrap_or(params.keep_alive.per_lease),
                    ..params.keep_alive
                },
                ..params
            },
            None => params,
        };
        // The request-id resolution the session's offer states, in the parameters both the
        // InitSyn a link dials with and the InitAck a link it takes answers are written from.
        #[cfg(feature = "handshake-offer")]
        let params = SessionInitParams {
            req_id_res: self
                .handshake_offer
                .req_id_res()
                .unwrap_or(params.req_id_res),
            ..params
        };
        // Bound hold first, so a refusal below drops the actions' handle before the link's hold,
        // whose retire reads the gate, and both before what was written in the row goes.
        let PlacedActions { held, actions } =
            self.place_actions(sink, params, clock.clone(), role, row);
        #[cfg(feature = "link-settings")]
        if let Some(origin) = stated.and_then(|stated| stated.initial_sn) {
            actions.state_initial_sn(origin);
        }
        if let Some(node) = node {
            actions.expect_peer_zid(node);
        }
        #[cfg(feature = "south-bound")]
        actions.set_south_partition(self.south.clone());
        // The patch level a dialled link's InitSyn announces. A link the session takes answers
        // from its current level, the lower of it and the dialler's, as upstream's acceptor does.
        #[cfg(feature = "handshake-offer")]
        if let (SessionRole::Initiator, Some(level)) = (role, self.handshake_offer.patch()) {
            let announced = actions.announce_patch(level);
            debug_assert!(
                announced,
                "the open admits a patch offer only in a build that stages the InitSyn"
            );
        }
        written.0 = Some(at);
        // An acceptor mints a cookie at each InitAck from a nonce its binding draws from the
        // session's source, and one whose source is dry refuses every handshake (fail closed): a
        // source that is dry now is not a link to accept. One that holds each accept itself
        // (without `accept-cookie`) draws nothing for it.
        #[cfg(all(feature = "listen", feature = "accept-cookie"))]
        if matches!(role, SessionRole::Acceptor)
            && wz_session_core::entropy::EntropySource::try_next_u64(&mut *entropy).is_err()
        {
            return Err(TransportRefusal::EntropyUnavailable);
        }
        // What the link offers, on its fresh actions before its handshake sends or reads anything:
        // the peer's offer is merged in as its Init is read.
        #[cfg(any(
            feature = "transport-qos",
            feature = "transport-lowlatency",
            feature = "transport-compression",
            feature = "transport-shm"
        ))]
        {
            #[cfg(not(feature = "session-extqos"))]
            let staged = actions.apply_offer(&self.offer);
            #[cfg(feature = "session-extqos")]
            let staged = actions.apply_offer(&self.offer_of(endpoint));
            debug_assert!(
                staged.is_ok(),
                "the open admits only an offer its build carries: {staged:?}"
            );
        }
        // The authentication of the link's side, one dispatch of every method the session states
        // for it, its own so no two handshakes share a challenge, installed before its InitSyn is
        // sent or read. The methods are in the order the tokio engine's node lists them.
        #[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
        {
            let mut methods: alloc::vec::Vec<
                alloc::boxed::Box<dyn wz_session_core::auth_dispatch::AuthMethod>,
            > = alloc::vec::Vec::new();
            #[cfg(feature = "auth-pubkey")]
            methods.extend(self.pubkey.as_ref().map(|auth| auth.method(role)));
            #[cfg(feature = "auth-usrpwd")]
            methods.extend(self.usrpwd.as_ref().and_then(|auth| auth.method(role)));
            if !methods.is_empty() {
                actions.install_auth_dispatch(wz_session_core::auth_dispatch::AuthDispatch::new(
                    methods,
                ));
            }
        }
        // The multilink extension, on its own envelope beside the authentication, its own dispatch
        // so no two handshakes share a challenge.
        #[cfg(feature = "transport-multilink")]
        if let Some(links) = self.peer_links.as_ref() {
            actions.install_multilink_dispatch(links.dispatch(role));
        }
        // The shared memory's challenge, on its own extension: each link's dispatch runs its own
        // exchange over the session's one segment.
        #[cfg(feature = "transport-shm")]
        if let Some(segment) = self.shm.as_ref() {
            actions.install_shm_auth(alloc::boxed::Box::new(segment.clone()));
        }
        // One reference on the link, which its gates hold (`SharedPump::share`), read as the type
        // the stack's links are.
        let pump = <PumpOf<T> as SharedPump<CountOf<T>>>::share(pump);
        #[cfg(feature = "key-wire-forms")]
        let key_form = Some(self.key_form_of(endpoint));
        #[cfg(not(feature = "key-wire-forms"))]
        let key_form = None;
        calls.link_made(face, &actions, key_form);

        // What the session's read waits on for the link's input and its room, read off it before
        // its gates take it.
        let (input_wait, room_wait) = (pump.input_wait(), pump.room_wait());
        let gate = calls.gate(pump, &actions);
        let link = K::gated_link(&gate);
        let (dispatch, session) = calls.wire_parts(face, actions.clone(), &gate);
        Ok(WireBuilt {
            fields: PumpFields {
                link,
                actions,
                entropy: entropy.clone(),
                clock: clock.clone(),
                config: SessionDriveConfig {
                    timeouts,
                    role,
                    max_iters: None,
                },
            },
            dispatch,
            session,
            link,
            input_wait,
            room_wait,
            held,
        })
    }

    /// Begin a dial of the session's endpoint at row `row` for the face at `at` and ask it once
    /// ([`LinkSupervisor::ask_dial`]): one the network has not answered yet is put in the face,
    /// and `None` is handed back; one answered at once is handed back with its answer. Refused
    /// with why when the endpoint does not parse or the network refuses the dial at once.
    // Always inlined: its one caller held these values in its own frame.
    #[inline(always)]
    pub fn dial_row(
        &mut self,
        faces: &mut FaceRowsOf<T>,
        at: usize,
        row: usize,
    ) -> Result<AnswerOf<T>, Refusal> {
        let begun = self.begin_dial(DialPeer::in_row(self.endpoints.dial_text(row), row))?;
        Ok(self.links.ask_dial(faces, at, begun, row, &self.endpoints))
    }

    /// The link a dial of `endpoint` answered with, or why it is none: the endpoint and the
    /// network's refusal.
    pub fn dialled(
        &self,
        endpoint: Option<&DialEndpoint>,
        answer: Result<OpenedOf<T>, LinkOpenError>,
    ) -> Result<OpenedOf<T>, TransportRefusal> {
        answer.map_err(|refused| {
            TransportRefusal::Unreachable(EndpointRefusal::new(
                endpoint.map_or(EndpointAt::Unnamed, EndpointAt::from),
                Refusal::Link(refused),
            ))
        })
    }

    /// The next connection that waits on the ports the session listens on, from port `*at` on,
    /// with the endpoint its port is stated for and the port's row in the list the session listens
    /// on, which names the link whatever ports broke before it. A port that had no socket or buffer
    /// for one just now is passed, and looked at again on the next step; one that is broken for
    /// good is let go of, its row left free, and passed. A port whose open, under way
    /// when the session listened, was refused is let go of too, and answered as the
    /// [`TransportRefusal::Listen`] of its endpoint, which the session judges as its open judges a
    /// port it could not listen on. `None` once every port was looked at.
    #[cfg(feature = "listen")]
    // Always inlined: its one caller held these values in its own frame.
    #[inline(always)]
    pub fn next_accepted(
        &mut self,
        at: &mut usize,
    ) -> Option<Result<AcceptedOf<T>, TransportRefusal>> {
        while let Some(accepted) = self.links.accept_at(*at) {
            match accepted {
                Accepted::Link(opened, endpoint, row) => return Some(Ok((opened, endpoint, row))),
                Accepted::Idle | Accepted::Broken => *at = at.saturating_add(1),
                Accepted::Refused(row, why) => {
                    return Some(Err(TransportRefusal::Listen(EndpointRefusal::new(
                        EndpointAt::Listen(row),
                        Refusal::Link(why),
                    ))))
                }
            }
        }
        None
    }

    /// Whether a group took a datagram its next step reads (`group`): it is stepped again at
    /// once, its task taking one a step.
    #[cfg(feature = "group")]
    pub fn group_took_input<'g>(groups: impl IntoIterator<Item = &'g GroupOf<T>>) -> bool {
        groups.into_iter().any(GroupRecord::took_input)
    }

    /// Whether a group took a datagram this step reads, leaving the mark for the read that asks
    /// [`Self::group_took_input`] (`group`).
    #[cfg(feature = "group")]
    pub fn group_holds_input<'g>(groups: impl IntoIterator<Item = &'g GroupOf<T>>) -> bool {
        groups.into_iter().any(GroupRecord::holds_input)
    }

    /// When a group's session is next due with nothing arriving, in whole milliseconds of the
    /// session's clock rounded up (`group`): its beacon, its sweep, what the session pushed onto
    /// it, its join again.
    #[cfg(feature = "group")]
    pub fn groups_due_ms<'g>(groups: impl IntoIterator<Item = &'g GroupOf<T>>) -> Option<u64> {
        groups
            .into_iter()
            .filter_map(GroupRecord::due_us)
            .min()
            .map(|due_us| due_us.div_ceil(1_000))
    }

    /// Whether a group's stack gives no wait for its input, so the group is looked at on its tick
    /// (`group`).
    #[cfg(feature = "group")]
    pub fn group_unwaited<'g>(groups: impl IntoIterator<Item = &'g GroupOf<T>>) -> bool {
        groups.into_iter().any(GroupRecord::unwaited)
    }

    /// What a read waits on for at most `most_us` microseconds: the input of every link and port, and
    /// each of `others` after them, the groups' (`Self::group_inputs`), since a wait over several
    /// is made by the first and a link's names a group's socket to the platform beside its own;
    /// `beside` ends it as well. `now_us` reads the session's clock, once, and only for a face with
    /// a time to be looked at again. Gathered in `room`, the reader's buffer
    /// ([`LinkSupervisor::idle_wait`]), a face of `rows` whose row is lent passed over.
    pub fn idle_wait(
        &mut self,
        room: &mut WaitRoom,
        rows: WaitedFaces<'_, FaceRowsOf<T>, impl RowsLent>,
        others: impl Iterator<Item = LinkWait>,
        most_us: u64,
        now_us: &mut dyn FnMut() -> u64,
        beside: Option<LinkWait>,
    ) -> IdleWait {
        self.links
            .idle_wait(room, rows, most_us, now_us, others, beside)
    }

    /// What a read waits on for the input of each of `groups` whose session runs and whose stack
    /// gives a wait (`group`).
    #[cfg(feature = "group")]
    pub fn group_inputs<'g>(
        groups: impl IntoIterator<Item = &'g GroupOf<T>>,
    ) -> impl Iterator<Item = LinkWait> {
        groups.into_iter().filter_map(GroupRecord::input)
    }

    /// Ask each group's session to stop, so that its next step tells the group it leaves and lets
    /// the group's link go; whether the session joined any (`group`).
    #[cfg(feature = "group")]
    pub fn stop_groups<'g>(groups: impl IntoIterator<Item = &'g GroupOf<T>>) -> bool {
        let mut joined = false;
        for group in groups {
            group.stop();
            joined = true;
        }
        joined
    }
}
