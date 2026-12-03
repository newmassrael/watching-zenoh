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
use core::ops::Deref;
use core::ptr::NonNull;

use wz_runtime_core::TimeSource;
use wz_session_core::bounded::Storage;
use wz_session_core::driver_loop::{DriverOutcome, EventSink};
#[cfg(feature = "group")]
use wz_session_core::group_locator::parse_group_locator;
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
#[cfg(feature = "shared-key-ids")]
use wz_session_core::shared_key_ids::LinkKeyForms;
use wz_session_core::step_lend::LendCell;
use wz_session_core::unicast_rx::RouterLend;

use super::{EndpointAt, EndpointRefusal, LinkCalls, Refusal, TransportRefusal, TransportSession};
#[cfg(feature = "group")]
use super::{GroupHalves, GroupRecord};
use crate::dial::Begun;
use crate::executor::SpawnRefusal;
#[cfg(feature = "listen")]
use crate::faces::Accepted;
use crate::faces::{
    DialAnswer, DialEndpoint, EndpointTexts, FaceId, FacePlaces, FaceRead, FaceRecord, FaceWire,
    HeldTaskEnd, IdleWait, LinkEnd, LinkSupervisor, OwedSlot, RowsLent, WaitRoom, WaitedFaces,
    Wire,
};
#[cfg(feature = "group")]
use crate::group_transport::SplitGroup;
use crate::link_cells::{CellOwner, CellRc, CellRef, CountKind, OneTask, PlacedHalves};
#[cfg(feature = "listen")]
use crate::locator_text::parse_listen_locator;
use crate::reassembly_rx::{ChainStore, SessionReassembly, SESSION_REASSEMBLY_SLOTS};
use crate::session_drive::{
    place_session_with_router, spawn_session_with_router, LinkOpenError, LinkWait, OpenedLink,
    PumpFields, SessionDatagramLink, SessionDriveConfig, SessionLinks, SessionPump, SessionRole,
    SharedPump, WaitOn,
};
use crate::session_runtime::{
    CoopActions, EntropyCount, GatedHold, RowCell, SessionEntropy, SessionHandle,
};
use crate::sync::LockKind;
use crate::{ClockSource, CoopLocalJoinHandle, CoopLocalSet, CoopRuntime, CoopTime};
use wz_session_core::caps;
use wz_session_core::chain_staging::ChainStaging;
use wz_session_core::due_word::DueLend;
use wz_session_core::link_life::{Effects, LinkRole};
use wz_session_core::reassembly_dispatch::ChainPeers;
use wz_session_core::row_link::{GateTable, RowGate};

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
/// ([`TransportState::place_link`]): it stages its fragments in the Router of the face it serves,
/// lent through the place the link holds, as a task's pump does.
pub type LinkPump<T, P> = SessionPump<
    <T as TransportFaces>::Clock,
    P,
    SinkOf<T>,
    RouterLend<RouterOf<T>, <T as TransportFaces>::RouterPlace>,
    <T as TransportFaces>::Lock,
>;

/// A reassembly Router of the transport of `T`, holding the chains of the peers its links compose
/// it for ([`TransportFaces::Peers`]) in the buffers the storage of its tables gives them
/// ([`TransportFaces::Policy`]).
pub type RouterOf<T> = SessionReassembly<<T as TransportFaces>::Peers, ChainsOf<T>>;

/// The staging of a reassembly Router of the transport of `T`, as the storage of its tables says.
type ChainsOf<T> = <<T as TransportFaces>::Policy as ChainStore>::Chains;

/// The handle on the actions of a link's session over the transport of `T`.
type LinkHandle<T> =
    SessionHandle<<T as TransportFaces>::Clock, SinkOf<T>, <T as TransportFaces>::Lock>;

/// The session's clock over the transport of `T`.
type LinkTime<T> = CoopTime<<T as TransportFaces>::Clock>;

/// A connection taken from a port the session listens on: its link, the endpoint the port is
/// stated for, and the port's row in the list the session listens on.
#[cfg(feature = "listen")]
pub type AcceptedOf<T> = (OpenedOf<T>, Option<DialEndpoint>, usize);

/// What the cell of the actions of a link over the transport of `T` holds, and the place a face's
/// row keeps for the actions of the link it places itself ([`PumpPlace::actions`]).
pub type ActionsCellOf<T> = ActionsCell<LinkRuntime<T>, LinkTime<T>>;

/// What the cell of a link's actions holds: the actions, and beside them the two halves they hold,
/// the link's own state and the session's kernel, which the actions reach by references that
/// count nothing (`TransportState::place_actions`). The last handle on the actions drops the
/// three in the order they are declared, the actions first, whose drop reaches no half.
pub struct ActionsCell<R: SessionRuntime, T: TimeSource> {
    actions: SessionLinkActions<R, T>,
    link: LinkState<R>,
    core: SessionCore<R, T>,
    /// The actions reach `link` and `core`, fields of this same value, by references that count
    /// nothing: the value is written in its place and never moved, and a borrow of it as a whole,
    /// its drop's, must not take those fields from the references.
    _pinned: core::marker::PhantomPinned,
}

/// The owner of the cell of the actions of a link over the transport of `T` that runs as a task:
/// the one handle that drops them, which the link's hold keeps until its retire has found the gate
/// in the session's gate table. Every other handle on the actions counts nothing.
type ActionsOwnerOf<T> = CellOwner<ActionsCellOf<T>, CountOf<T>>;

/// The owner of a link over the network of `T`, as its stack hands it to the session's sink.
type OwnerOf<T> = CellOwner<SinkOf<T>, CountOf<T>>;

/// What keeps a link over the transport of `T` that runs as a task while its session runs: its
/// owner with the gate's place on it, and the owner of the actions' cell, where the gate lies.
pub type TaskHoldOf<T> = GatedHold<SinkOf<T>, CountOf<T>, DueWordOf<T>, ActionsOwnerOf<T>>;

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

/// The wire a face keeps of a link over the transport of `T` whose session half is `S`, ended by
/// `E`: its facts held by a reference on the link.
pub type WireOver<T, S, E> = Wire<S, E, CountOf<T>>;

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
    /// What a face holds of its link while the link is up or in its handshake: the session's half
    /// of the link itself, or a handle on the place that holds it apart from the session's state.
    type Wire: FaceWire;
    /// The engine's record of one face.
    type Face: FaceRecord<
        <Self::Lock as LockKind>::LinkCount,
        Wire = Self::Wire,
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
    /// The handle on the place the session lends its Router in ([`TransportState::lend`]): a
    /// counted cell, or one the session's arena holds.
    type RouterPlace: Deref<
            Target = LendCell<SessionReassembly<Self::Peers, <Self::Policy as ChainStore>::Chains>>,
        > + Clone
        + 'static;
    /// The Router as the transport holds it ([`TransportState::router`]): the session's one
    /// Router, or nothing where the session keeps its Router apart from its state, beside the
    /// pump of the one link it steps itself, so that a receive that lends the Router does so with
    /// nothing of the session's state held.
    type Router: TransportRouter;
    /// The storage of the transport's own rows, the texts of the session's endpoints and the
    /// buffers its reassembly chains stage into: the rows and the table its open lent, or, where
    /// the session's tables take their memory on use, rows of the allocator counted to the
    /// endpoints it names and taken at the first text written, and a buffer of each chain's own
    /// taken at its first fragment ([`ChainStore`]).
    type Policy: Storage + ChainStore;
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
    S: ChainStaging<SESSION_REASSEMBLY_SLOTS, { caps::PICO_FRAG_MAX_BYTES }>,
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

/// The transport of a session over the faces of [`crate::faces`]: the session's links and what
/// their handshakes and receives are handed. What a link coming up or going does to the session's
/// tables, its replay and its watchers is the session's to carry out, with the values this
/// answers.
pub struct TransportState<T: TransportFaces> {
    /// Whether the links' pool of outbound slots is smaller than the links (`TX_POOL_SLOTS`), so
    /// that a link may find every slot held by another link's frame its stream has not finished:
    /// a publish that may not be dropped then waits for a slot with nothing of the session held
    /// (the engine's publish to a link).
    #[cfg(feature = "listen")]
    pub tx_pool_short: bool,
    /// The session's faces, each at the place the session's tables name it by for as long as it
    /// is held, the dial role's at the first, which is never taken out, over the network their
    /// links are opened on: the faces' links, the dials
    /// under way, the ports listened on and a read's waits are the driver's
    /// (`wz_runtime_coop::faces`). What is declared is declared over each face, and a get is
    /// asked of each.
    pub links: LinkSupervisor<T::Links, T::Face, CountOf<T>>,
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
    /// Where each link's gates are placed when the session makes the link, where they hold the
    /// link back (`LinkCalls::gate`): the cells the arena lent, the heap for a plan that laid out
    /// none, or the heap alone where the links' kind lends no table ([`CountKind::Cells`]).
    pub gate_cells: <CountOf<T> as CountKind>::Cells,
    /// Where each link's actions are placed when the session makes the link, with the two halves
    /// they hold beside them (its own state and the session's kernel, [`ActionsCell`]), as its
    /// gates are.
    pub actions_cells: <CountOf<T> as CountKind>::Cells,
    /// The gates every send of each link that runs as a task resolves its link through, one taken
    /// by each such link while it lives: the session's table, whose gates never move nor go back
    /// to their first generation, so a place a send keeps past its link answers that it is gone
    /// ([`GateTable`], the per-session gate table of ruling g2). Empty where no link runs as a
    /// task. A gate is not kept beside the link's actions, whose cell's drop takes its value by a
    /// unique borrow while the link's own drop still resolves through its place, nor in the face's
    /// record, which is let go of and built again, its gate's generation with it.
    pub row_gates: GateTable<DueWordOf<T>>,
    /// The key-wire form of each link the session opens: the session's, and the one stated for an
    /// endpoint apart from it (`shared-key-ids`).
    #[cfg(feature = "shared-key-ids")]
    pub key_forms: LinkKeyForms,
    /// What a link the session opens states apart from the session's, by the endpoint it was
    /// dialled to, taken on or joined on: its width and its first sequence number
    /// (`link-settings`).
    #[cfg(feature = "link-settings")]
    pub link_settings: LinkStatements,
    /// The one reassembly Router of the session, which its links share: its chains are keyed by
    /// their peers where its links are several peers' (`TransportFaces::Peers`), and staged in
    /// the session's buffers for them, each claimed by a chain while it is open, lent from the
    /// arena (`ArenaPlan::reassembly`). The session sweeps it and ends a lost peer's chains; its
    /// links' receives reach it only while the session's pass of its tasks lends it
    /// ([`RouterLend::lend_for`]). None where the session keeps it apart
    /// ([`TransportFaces::Router`]).
    pub router: T::Router,
    /// Where the session lends its Router to its links' receives, each link's task holding the
    /// place: lent for the length of a pass of the tasks and at no other time. A link whose owner
    /// steps it itself looks for its Router in a place of its own face's instead
    /// ([`PumpPlace::lend`]).
    pub lend: RouterLend<RouterOf<T>, T::RouterPlace>,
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

/// What the making of a link's session is handed beside the link ([`TransportState::make_wire`]):
/// the parameters the session opens it with, and what it borrows of the session's driver (the set
/// its task runs on, its source of entropy, its clock and the deadlines of its handshake).
pub struct WireMaking<'a, C: ClockSource + 'static, N: EntropyCount = OneTask> {
    /// The parameters the link's session is opened with.
    pub params: SessionInitParams,
    /// The set the link's task is spawned on.
    pub local: &'a CoopLocalSet<C>,
    /// The session's one source of entropy, which every link's handshake draws from.
    pub entropy: &'a mut SessionEntropy<N>,
    /// The session's clock.
    pub clock: &'a CoopTime<C>,
    /// The deadlines of the link's handshake.
    pub timeouts: SessionTimeouts,
}

/// What a link the session places itself is opened as ([`TransportState::place_wire`]): the
/// face it serves, the role of its handshake, and the endpoint it was dialled to or taken on.
pub struct OpenedAs<'e> {
    /// The face the link serves.
    pub face: FaceId,
    /// The role of the link's handshake.
    pub role: SessionRole,
    /// The endpoint the link was dialled to or taken on, when it was dialled from the session's.
    pub endpoint: Option<&'e DialEndpoint>,
}

/// Where the session of a link its owner steps itself is built, and how the owner ends it
/// ([`TransportState::place_wire`]).
pub struct PumpPlace<'p, T: TransportFaces, E> {
    /// The place the pump is built in, which its owner drops it in.
    pub place: &'p mut MaybeUninit<LinkPump<T, LinkOf<T>>>,
    /// How the owner tells the link's session ended, and ends it.
    pub end: E,
    /// Where the pump's receive looks for the Router its owner lends it for each step: a place of
    /// the face the link serves, which no other face's pump looks in, so a pump reaches its own
    /// face's Router alone while another thread steps another face's.
    pub lend: RouterLend<RouterOf<T>, T::RouterPlace>,
    /// The word of the owner's row the link keeps its due in, where the owner reads its links'
    /// dues from its rows for its one wait (`wz_session_core::due_word`); `None`, the link's own.
    pub due: Option<DueLend<DueWordOf<T>>>,
    /// The gate of the owner's row the link is placed in, which every send of the link's session
    /// resolves through and which the owner retires before it lets the link's bytes go
    /// ([`PlacedWire::held`]).
    pub gate: &'p RowGate<DueWordOf<T>>,
    /// The place in the owner's row the link's actions are written in, with the two halves they
    /// hold ([`ActionsCell`]), holding nothing: every handle on the actions is a reference into
    /// it that counts nothing ([`CoopActions`]), and the owner drops the value there once it
    /// let go of every holder of one, keeping the place unmoved until then.
    pub actions: NonNull<ActionsCellOf<T>>,
}

/// Where a link's making places its actions and the gate its sends resolve the link through
/// ([`TransportState::place_actions`]).
enum RowLend<'g, T: TransportFaces> {
    /// A link its owner places in its row ([`PumpPlace`]): the word the link keeps its due in
    /// (`None`, its own), the place its actions are written in and the row's gate.
    Row {
        due: Option<DueLend<DueWordOf<T>>>,
        actions: NonNull<ActionsCellOf<T>>,
        gate: &'g RowGate<DueWordOf<T>>,
    },
    /// A link that runs as a task ([`TransportState::make_wire`]): its due is its own, its actions
    /// lie in a cell of the session's table ([`ActionsCell`]) and it sends through a gate of the
    /// session's gate table ([`TransportState::row_gates`]).
    Task,
}

/// The actions a link's making placed ([`TransportState::place_actions`]): the handle on them,
/// the link's owner with the gate's place on it, and, for a link that runs as a task, the owner of
/// the actions' cell (`None` where the owner's row holds them).
struct PlacedActions<T: TransportFaces> {
    actions: LinkHandle<T>,
    held: HeldOf<T>,
    owner: Option<ActionsOwnerOf<T>>,
}

/// Write at `at` the actions of a link over the transport of `T` that send through `place`,
/// opened with `params` on `clock`, and beside them the two halves they hold, the link's due kept
/// in its owner's row where `due` lends one.
///
/// # Safety
/// `at` is the place of a whole [`ActionsCell`], aligned and holding nothing, which stays where
/// it lies and whose value is dropped only once every handle on the actions is let go of: the
/// halves are written whole before the handles on them are made, the handles are kept by the
/// actions alone, and the cell neither moves nor drops the halves while a handle on the actions
/// lives, the actions dropped before them.
// Always inlined: each of its two callers held these values in its own frame.
#[inline(always)]
unsafe fn write_actions<T: TransportFaces>(
    at: *mut ActionsCellOf<T>,
    place: LinkPlaceOf<T>,
    params: SessionInitParams,
    clock: LinkTime<T>,
    due: Option<DueLend<DueWordOf<T>>>,
) {
    // SAFETY: `at` is the place of a whole cell's value, aligned and holding nothing (the
    // caller's), so its fields are places of their types, apart and holding nothing.
    unsafe {
        core::ptr::addr_of_mut!((*at)._pinned).write(core::marker::PhantomPinned);
        let link = core::ptr::addr_of_mut!((*at).link);
        let kernel = core::ptr::addr_of_mut!((*at).core);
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
        core::ptr::addr_of_mut!((*at).actions).write(actions);
    }
}

/// The actions a link's making wrote in its owner's row (`RowLend::actions`), dropped there if
/// the making is refused after them, so the row's place holds nothing again. Declared before what
/// the making builds, it goes after every handle on the actions made on the way.
struct RowWritten<T: TransportFaces>(Option<NonNull<ActionsCellOf<T>>>);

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

/// A link whose session its owner steps itself, made ([`TransportState::place_wire`]): the
/// wire its face keeps, what the session hands its reads to, and the pump, in its place.
pub struct PlacedWire<
    'p,
    T: TransportFaces,
    K: LinkCalls<T::Clock, T::Lock, StackLinkOf<T>, SinkOf<T>>,
    E,
> {
    /// The wire the face keeps.
    pub wire: WireOver<T, K::Session, E>,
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
    actions_owner: Option<ActionsOwnerOf<T>>,
    gate_owner: K::GateOwner,
}

/// What the end of a link over the transport of `T` that runs as a task owns, by the session's
/// calls `K`: what owns its gates, which read the link, then the link's hold, dropped in that
/// order after the task (`crate::faces::HeldTaskEnd`).
pub type TaskOwnersOf<T, K> = (
    <K as LinkCalls<
        <T as TransportFaces>::Clock,
        <T as TransportFaces>::Lock,
        StackLinkOf<T>,
        SinkOf<T>,
    >>::GateOwner,
    TaskHoldOf<T>,
);

/// The wire [`TransportState::make_wire`] makes of a link over the transport of `T` by the
/// session's calls `K`: the session's half, ended by an end that owns the link and its gates.
pub type TaskWireOf<T, K> = WireOver<
    T,
    <K as LinkCalls<
        <T as TransportFaces>::Clock,
        <T as TransportFaces>::Lock,
        StackLinkOf<T>,
        SinkOf<T>,
    >>::Session,
    HeldTaskEnd<TaskOwnersOf<T, K>>,
>;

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

    /// Begin a dial of `endpoint`, which the network answers later: of the address it names, or of
    /// a host it names at the addresses the network resolves it to, the one dial of every
    /// endpoint ([`LinkSupervisor::begin_dial`]). Refused with why when the endpoint does not
    /// parse, names a host no dial of a name reaches over these links, or the network refuses the
    /// dial at once; the caller, which knows which endpoint it handed, names it.
    // Always inlined: the dial role and a face added by the program each begin a dial, in the one
    // cold body of the faces' dial, which writes each refusal into its answer once.
    #[inline(always)]
    pub fn begin_dial(&self, endpoint: &str) -> Result<Begun<DialOf<T>>, Refusal> {
        // Over the stack its endpoint states, where the links hold more than one
        // (`link-settings`).
        #[cfg(feature = "link-settings")]
        {
            self.links
                .begin_dial_on(endpoint, self.carrier_of(endpoint))
        }
        #[cfg(not(feature = "link-settings"))]
        {
            self.links.begin_dial(endpoint)
        }
    }

    /// A link to `endpoint` refused for want of a cell of the session's tables, as one past the
    /// stack's buffers is. Out of line: each part of a link a cell holds is refused by it.
    #[cold]
    #[inline(never)]
    pub fn cells_exhausted(&self, endpoint: Option<&DialEndpoint>) -> TransportRefusal {
        TransportRefusal::Unreachable(EndpointRefusal::new(
            EndpointAt::of_dial(endpoint),
            Refusal::Link(LinkOpenError::Exhausted),
        ))
    }

    /// The actions of a link the session makes over `sink`, opened with `params` on `clock`, the
    /// two halves they hold (its own state and the session's kernel) and the gate every send of
    /// them resolves the link through, and what keeps the link while its session runs.
    ///
    /// A link its owner places in its row (`RowLend::Row`) has its actions written in the place the
    /// row lends and is sent through the row's gate, the handles on the actions references that
    /// count nothing; a link that runs as a task (`RowLend::Task`) has them written in one cell of
    /// the session's table ([`ActionsCell`]), which the last handle on the actions gives back, and
    /// is sent through a gate of the session's gate table ([`TransportState::row_gates`]), a link
    /// past the cells or the gates refused as one past the stack's buffers is, nothing of it made. Either way the actions reach the halves by references that count
    /// nothing, neither half is a value of a frame on the way to its place, and nothing on the
    /// link is counted: its owner is the hold, whose drop retires the gate before the link goes.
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
        endpoint: Option<&DialEndpoint>,
        row: RowLend<'_, T>,
    ) -> Result<PlacedActions<T>, TransportRefusal> {
        // A link is asked about only where the session admits its links: off, upstream's, each
        // link that ends its handshake is a face of its own.
        #[cfg(feature = "link-admission")]
        let admits = params.policy.link_admission();
        let placed = match row {
            RowLend::Row { due, actions, gate } => {
                // SAFETY: the gate lies in the owner's row, which stays where it lies longer than
                // any link it holds; the link lies in the cell the hold keeps, whose drop retires
                // the gate before the bytes go, and which the owner lets go of only with every hold
                // of the link let go of (`PlacedWire::held`).
                let place = unsafe { gate.place(NonNull::from(&*sink)) };
                let at = actions.as_ptr();
                // SAFETY: the row's place is aligned for a whole cell's value and holds nothing
                // (`PumpPlace::actions`), so the actions are written whole there; the handle is a
                // reference to their field, which the owner keeps where it lies, and drops, only
                // once every handle on the actions is let go of.
                let handle = unsafe {
                    write_actions::<T>(at, place, params, clock, due);
                    CoopActions::of_place(NonNull::new_unchecked(core::ptr::addr_of_mut!(
                        (*at).actions
                    )))
                };
                PlacedActions {
                    actions: handle,
                    held: RowCell::new(place, sink),
                    owner: None,
                }
            }
            RowLend::Task => {
                // SAFETY: the table's gates lie where they lie for the session's life, longer than
                // any link (`Self::row_gates`); the link lies in the cell the hold keeps, whose drop
                // retires the gate before the bytes go.
                let place = unsafe { self.row_gates.place(NonNull::from(&*sink)) }
                    .ok_or_else(|| self.cells_exhausted(endpoint))?;
                let claim = CellRc::<ActionsCellOf<T>, CountOf<T>>::claim_of(&self.actions_cells)
                    .ok_or_else(|| {
                    // The gate taken goes back: nothing was placed behind it.
                    place.retire();
                    self.cells_exhausted(endpoint)
                })?;
                // SAFETY: the maker writes the whole value and answers `Ok`: the actions over the
                // gate's place, with their halves. The cell stays where it lies while a handle on
                // it lives, and the hold keeps the link until the gate is retired.
                let made = unsafe {
                    claim.try_made(|cell: &mut MaybeUninit<ActionsCellOf<T>>| {
                        write_actions::<T>(cell.as_mut_ptr(), place, params, clock, None);
                        Ok::<_, core::convert::Infallible>(())
                    })
                };
                let (whole, ()) = match made {
                    Ok(made) => made,
                    Err(never) => match never {},
                };
                // SAFETY: the cell was made just now, so its handle is the one on it.
                let owner = unsafe { CellOwner::of_only_unchecked(whole) };
                let at = NonNull::from(&*owner).as_ptr();
                // SAFETY: the actions are a field of the owner's value, which the link's hold keeps
                // and drops only after every handle on the actions went: the task's, ended before
                // its end's owners go; the wire's session, dropped before its end; the gates',
                // whose keeper goes before the hold (`TaskOwnersOf`).
                let actions = unsafe {
                    CoopActions::of_place(NonNull::new_unchecked(core::ptr::addr_of_mut!(
                        (*at).actions
                    )))
                };
                PlacedActions {
                    actions,
                    held: RowCell::new(place, sink),
                    owner: Some(owner),
                }
            }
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
        Ok(placed)
    }

    /// The key-wire form of a link dialled to or taken on `endpoint`: the one stated for the
    /// endpoint apart from the session's, or the session's (`shared-key-ids`).
    #[cfg(feature = "shared-key-ids")]
    pub fn key_form_of(
        &self,
        endpoint: Option<&DialEndpoint>,
    ) -> wz_session_core::policy::KeyWireForm {
        self.key_forms
            .form_of(endpoint.map(|endpoint| endpoint.text(&self.endpoints)))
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

    /// Spawn the task of a link's session on `local`. The link's fragmented messages are staged
    /// by the session's one Router, which its links share, keyed by their peers, in buffers of the
    /// session's one table: a chain claims one when its first fragment arrives and gives it back
    /// when it ends, and a chain that finds none free is refused and counted. The link's task
    /// holds the place the Router is lent in, and reads the link by references the link's end
    /// owns. The runtime's cells were reserved at the open, one for each link the config admits: a
    /// link past them has no task to run its session.
    // Always inlined: its one caller held these values in its own frame.
    #[inline(always)]
    pub fn spawn_link<P, D>(
        &self,
        local: &CoopLocalSet<T::Clock>,
        fields: LinkFields<T, P>,
        dispatch: D,
    ) -> Result<CoopLocalJoinHandle<DriverOutcome>, TransportRefusal>
    where
        P: SessionDatagramLink + 'static,
        D: EventSink + 'static,
    {
        spawn_session_with_router(local, fields, self.lend.clone(), dispatch)
            .map_err(TransportRefusal::NoTask)
    }

    /// [`Self::spawn_link`] with no task: the link's session built in `place`, which its owner
    /// holds, steps itself and drops once no step of it is under way
    /// ([`place_session_with_router`]). Its receive looks for its Router in `lend`, the place of
    /// its owner's face, for the steps its owner lends the Router around. `None` when the Router
    /// could not be built in its place.
    // Always inlined: its one caller holds these values in its own frame.
    #[inline(always)]
    pub fn place_link<'p, P>(
        &self,
        place: &'p mut MaybeUninit<LinkPump<T, P>>,
        runtime: CoopRuntime<T::Clock, SinkOf<T>, T::Lock>,
        fields: LinkFields<T, P>,
        lend: RouterLend<RouterOf<T>, T::RouterPlace>,
    ) -> Option<&'p mut LinkPump<T, P>>
    where
        P: SessionDatagramLink + 'static,
    {
        place_session_with_router(place, runtime, fields, lend)
    }

    /// Open the link of the group `endpoint` names (`group`), read here once for every stack
    /// (`parse_group_locator`). A member's link is reported by the endpoint the group was joined
    /// by, in a row of `GROUP_ROW_LEN` bytes, which holds the bound of every kind the build joins:
    /// the reading refuses an endpoint past its kind's bound before the group is joined, so no row
    /// of this engine is held on the heap. Refused with why; the caller, which knows which of the
    /// config's groups it handed, names it.
    #[cfg(feature = "group")]
    // Out of line: the reading of the endpoint and the opening of the stack's sockets are the
    // stack's, one body however the session's join that asks for them is built.
    #[inline(never)]
    pub fn open_group(&self, endpoint: &str) -> Result<GroupHalves<GroupTransportOf<T>>, Refusal> {
        let group = parse_group_locator(endpoint).map_err(Refusal::GroupEndpoint)?;
        // Over the stack its endpoint states, where the links hold more than one
        // (`link-settings`).
        #[cfg(feature = "link-settings")]
        let joined = self
            .links
            .links()
            .open_group_on(endpoint, &group, self.carrier_of(endpoint));
        #[cfg(not(feature = "link-settings"))]
        let joined = self.links.links().open_group(endpoint, &group);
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
    /// [`GroupRecord::joined`]). A client whose router went away holds none until a dial of it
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
        self.links.count_ports(self.endpoints.listens());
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
        // its endpoint (`shared-key-ids`, `link-settings`), which the port names by its row.
        #[cfg(any(feature = "shared-key-ids", feature = "link-settings"))]
        let named = Some(row);
        #[cfg(not(any(feature = "shared-key-ids", feature = "link-settings")))]
        let named = None;
        // Over the stack its endpoint states, where the links hold more than one.
        #[cfg(feature = "link-settings")]
        let listened = {
            let carrier = self.carrier_of(endpoint);
            self.links.listen_on(at, row, named, carrier)
        };
        #[cfg(not(feature = "link-settings"))]
        let listened = self.links.listen(at, row, named);
        listened.map_err(|why| refused(Refusal::Link(why)))
    }

    /// Whether a link of the session holds input it has already taken from its stack: with a
    /// group that took a datagram its next step reads (`Self::group_took_input`), what makes a
    /// read's wait none ([`Self::idle_wait`]), a face whose row is lent passed over.
    pub fn holds_input(&self, faces: WaitedFaces<'_, FaceRowsOf<T>, impl RowsLent>) -> bool {
        self.links.holds_input(faces)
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
        let FaceRead { role, input } = self.links.read_face(rows, at, id, now_us, answer, dialled);
        // The face is read out of line, so its role is a value here; a table of the dial role's
        // face alone holds no other role, which this step then knows when compiled.
        let role = if <FaceRowsOf<T> as FacePlaces<T::Face, CountOf<T>>>::TAKES {
            role
        } else {
            LinkRole::Dial
        };
        let effects = self
            .links
            .place_mut(rows, at)
            .and_then(|place| place.face.life_mut(place.row))
            .map_or(Effects::default(), |life| life.input(input, now_us));
        FaceStep { role, effects }
    }

    /// End the handshake of the face at `at` that is over, and say why: the Close its peer sent,
    /// its task's end, or its deadline. Its task is told to stop, and ends in the session's next
    /// pass of its tasks; the link is let go of then by the caller.
    pub fn end_handshake(&self, faces: &FaceRowsOf<T>, at: usize) -> Refusal {
        let why = Refusal::from(self.links.handshake_end(faces, at));
        self.links.abort_link(faces, at);
        why
    }

    /// The session of the link `opened` as face `face`, in `role`, dialled to or taken on
    /// `endpoint` and opened with `making`'s parameters: its actions placed with their halves in their cell, its
    /// pump behind the gates the session puts it behind (`calls`), placed in theirs, and its task
    /// spawned. What the session's tables keep of the link is the session's to do (`LinkCalls`).
    /// [`TransportRefusal::EntropyUnavailable`] when an acceptor's source is dry, since its
    /// binding would refuse every handshake.
    ///
    /// The wire's end owns the link and its gates and ends the task before it lets them go; the
    /// task and the session's half read them by references alone (`HeldTaskEnd`). An end let go
    /// of inside its own task's pass owes them to `owed`, the face's slot, paid after the pass.
    ///
    /// # Safety
    /// `owed` lies where it is, and is paid after each pass of the session's set, for as long as
    /// the wire lives: the face's row holds both.
    // Always inlined: its one caller is never inlined, so what is built here lies in that frame,
    // which has returned before the link's task first runs.
    #[inline(always)]
    pub unsafe fn make_wire<K: LinkCalls<T::Clock, T::Lock, StackLinkOf<T>, SinkOf<T>>>(
        &self,
        calls: &mut K,
        opened: OpenedOf<T>,
        opened_as: OpenedAs<'_>,
        making: WireMaking<'_, T::Clock, SharedOf<T>>,
        owed: &OwedSlot<TaskOwnersOf<T, K>>,
    ) -> Result<TaskWireOf<T, K>, TransportRefusal>
    where
        K::Dispatch: EventSink + 'static,
    {
        let local = making.local;
        let built = self.build_wire(
            calls,
            opened,
            opened_as,
            making,
            RowLend::Task,
            &mut RowWritten(None),
        )?;
        // SAFETY: the gate the place of `built.held` names lies in the session's gate table, which
        // outlives the hold; `built.actions_owner` owns the cell of the actions beside it.
        let hold = unsafe { GatedHold::new(built.held, built.actions_owner) };
        // Refused, the task's parts go first (in `spawn_link`), then the session's half and the
        // gates, which hold handles on the actions, and the hold, which owns them, last.
        let task = match self.spawn_link(local, built.fields, built.dispatch) {
            Ok(task) => task,
            Err(refused) => {
                drop(built.session);
                drop(built.gate_owner);
                drop(hold);
                return Err(refused);
            }
        };
        // SAFETY: the slot outlives the wire (this function's contract).
        let end = unsafe { HeldTaskEnd::new(task, (built.gate_owner, hold), owed) };
        Ok(Wire::over::<K::Link>(
            built.session,
            end,
            built.link,
            built.input_wait,
            built.room_wait,
        ))
    }

    /// [`Self::make_wire`] with no task: the link's session built in `place`, which its owner
    /// holds and steps itself ([`Self::place_link`]), ended by `end`. The wire, what the link's
    /// session hands its reads to, which the owner hands each step of the pump, and the pump.
    /// [`TransportRefusal::NoTask`] when the pump could not be built in its place.
    // Always inlined, as `make_wire` is: its one caller is never inlined.
    #[inline(always)]
    pub fn place_wire<'p, K, E: LinkEnd>(
        &self,
        calls: &mut K,
        opened: OpenedOf<T>,
        opened_as: OpenedAs<'_>,
        making: WireMaking<'_, T::Clock, SharedOf<T>>,
        place: PumpPlace<'p, T, E>,
    ) -> Result<PlacedWire<'p, T, K, E>, TransportRefusal>
    where
        K: LinkCalls<
            T::Clock,
            T::Lock,
            StackLinkOf<T>,
            SinkOf<T>,
            Link = StackLinkOf<T>,
            GateOwner = (),
        >,
    {
        let runtime = making.local.runtime().retyped();
        let PumpPlace {
            place,
            end,
            lend,
            due,
            actions,
            gate,
        } = place;
        let row = RowLend::Row { due, actions, gate };
        let mut written = RowWritten(None);
        let built = self.build_wire(calls, opened, opened_as, making, row, &mut written)?;
        let pump = self
            .place_link(place, runtime, built.fields, lend)
            .ok_or(TransportRefusal::NoTask(SpawnRefusal::NoTaskCell))?;
        written.keep();
        Ok(PlacedWire {
            wire: Wire::over::<K::Link>(
                built.session,
                end,
                built.link,
                built.input_wait,
                built.room_wait,
            ),
            dispatch: built.dispatch,
            pump,
            held: Some(built.held),
        })
    }

    /// What [`Self::make_wire`] and [`Self::place_wire`] share: the link's actions and their
    /// halves placed in their cell, the session's tables told of the link, its pump behind the
    /// gates, placed in theirs, and the parts the session's pump is built of.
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
        } = opened_as;
        // SAFETY: the pump goes to the link's task or its owner's row, and the sink to the hold
        // beside it, which outlives every read of the pump (`PlacedWire::held`, `HeldTaskEnd`).
        let (sink, pump) = unsafe { opened.into_parts() };
        let WireMaking {
            params,
            local: _,
            entropy,
            clock,
            timeouts,
        } = making;
        // The link's actions and their halves lie with the gate they send through in one cell of
        // the session's table, or in the place and behind the gate the owner's row lends: a link
        // made after the open takes no memory of the heap for them, and nothing on the link is
        // counted. What is written in the row goes again if the making is refused after it.
        let at = match &row {
            RowLend::Row { actions, .. } => Some(*actions),
            RowLend::Task => None,
        };
        // The width the link offers and the origin it announces, where its endpoint states them
        // apart from the session's (`link-settings`): the width in the parameters its handshake
        // reads, the origin among its handshake's facts, read where the Open's origin is decided.
        #[cfg(feature = "link-settings")]
        let stated = self.link_settings_of(endpoint);
        #[cfg(feature = "link-settings")]
        let params = SessionInitParams {
            seq_num_res: stated
                .and_then(|stated| stated.sn_resolution)
                .unwrap_or(params.seq_num_res),
            ..params
        };
        // Bound owner first, so a refusal below drops the actions' handle and the link's hold, whose
        // retire reads the gate, before the owner lets the actions and the gate go.
        let PlacedActions {
            owner: actions_owner,
            held,
            actions,
        } = self.place_actions(sink, params, clock.clone(), role, endpoint, row)?;
        #[cfg(feature = "link-settings")]
        if let Some(origin) = stated.and_then(|stated| stated.initial_sn) {
            actions.state_initial_sn(origin);
        }
        written.0 = at;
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
        // One reference on the link, which its gates hold (`SharedPump::share`), read as the type
        // the stack's links are.
        let pump = <PumpOf<T> as SharedPump<CountOf<T>>>::share(pump);
        #[cfg(feature = "shared-key-ids")]
        let key_form = Some(self.key_form_of(endpoint));
        #[cfg(not(feature = "shared-key-ids"))]
        let key_form = None;
        calls.link_made(face, &actions, key_form);

        // What the session's read waits on for the link's input and its room, read off it before
        // its gates take it.
        let (input_wait, room_wait) = (pump.input_wait(), pump.room_wait());
        // The gates take a cell of the session's table where they hold the link back, and a link
        // past the cells is refused as one past the buffers is.
        let (gate_owner, gate) = calls
            .gate(pump, &actions, &self.gate_cells)
            .ok_or_else(|| self.cells_exhausted(endpoint))?;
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
            actions_owner,
            gate_owner,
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
        let begun = self.begin_dial(self.endpoints.dial_text(row))?;
        Ok(self.links.ask_dial(faces, at, begun))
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
                EndpointAt::of_dial(endpoint),
                Refusal::Link(refused),
            ))
        })
    }

    /// The next connection that waits on the ports the session listens on, from port `*at` on,
    /// with the endpoint its port is stated for and the port's row in the list the session listens
    /// on, which names the link whatever ports broke before it. A port that had no socket or buffer
    /// for one just now is passed, and looked at again on the next step; one that is broken for
    /// good is let go of, and the port after it is at `*at` then. A port whose open, under way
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
                Accepted::Idle => *at = at.saturating_add(1),
                Accepted::Broken => {}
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

    /// What a read waits on for at most `most` milliseconds: the input of every link and port, and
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
        most: u32,
        now_us: &mut dyn FnMut() -> u64,
        beside: Option<LinkWait>,
    ) -> IdleWait {
        self.links
            .idle_wait(room, rows, most, now_us, others, beside)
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
