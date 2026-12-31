// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The transport's part of a session ([`TransportState`]): its links, the ports it listens on and
//! the groups it joined, and the reads and refusals that touch nothing else of the session. What a
//! link coming up or going does to the session's tables, its replay and its watchers is the
//! session's to carry out.
//!
//! The session's own records of a face and of a group are its engine's; the transport reads them
//! through the rows of [`PeerLink`] and [`GroupRecord`], named together by [`TransportFaces`].
//! What the engine listens on, joins, answers and reports is the engine's features of the same
//! names, which it forwards to this crate.

use core::mem::{ManuallyDrop, MaybeUninit};
use core::ptr::NonNull;

use wz_runtime_core::TimeSource;
use wz_session_core::bounded::SeqsGrow;
#[cfg(feature = "group")]
use wz_session_core::group_locator::{parse_group_locator, GroupLocator, PairRule};
use wz_session_core::link::SessionRuntime;
#[cfg(feature = "link-admission")]
use wz_session_core::link_admission::PlacedAdmission;
#[cfg(feature = "link-settings")]
use wz_session_core::link_settings::{LinkSettings, RowStatements};
use wz_session_core::placed::PlacedRef;
#[cfg(all(feature = "queryable", feature = "group"))]
use wz_session_core::response_sink::ResponseSink;
use wz_session_core::session_actions::{LinkState, MadeIn, SessionCore, SessionLinkActions};
use wz_session_core::session_init_params::LentInitParams;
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

use super::LinkCalls;
#[cfg(feature = "group")]
use super::{GroupHalves, GroupRecord};
use crate::dial::DialOver;
#[cfg(feature = "listen")]
use crate::dial::HostWalk;
#[cfg(feature = "listen")]
use crate::faces::Accepted;
#[cfg(feature = "link-settings")]
use crate::faces::EndpointRole;
#[cfg(feature = "listen")]
use crate::faces::PortsFound;
use crate::faces::{Dial, EndpointTexts, FaceId, FacePlaces, LinkSupervisor, MadeOn, PeerLink};
use crate::link_cells::{CellRef, CountKind, OneTask, PlacedHalves};
#[cfg(feature = "listen")]
use crate::locator_text::{read_listen_target, DialTarget};
use crate::reassembly_rx::{
    ChainStore, SessionReassembly, SESSION_CHAIN_CAP, SESSION_REASSEMBLY_SLOTS,
};
#[cfg(feature = "group")]
use crate::session_drive::LinkWait;
#[cfg(feature = "listen")]
use crate::session_drive::PortLocator;
use crate::session_drive::{
    DynLink, LinkBody, LinkReadiness, LinkRecord, MadeHold, PlacedBody, PumpFields,
    SessionDatagramLink, SessionDriveConfig, SessionLinks, SessionRole, SharedPump, WaitOn,
};
use crate::session_runtime::{CoopActions, SessionEntropy, SessionHandle};
use crate::sync::LockKind;
use crate::{ClockSource, CoopLocalSet, CoopRuntime, CoopTime};
use wz_runtime_core::error::SpawnRefusal;
use wz_session_core::chain_staging::ChainStaging;
use wz_session_core::due_word::DueLend;
use wz_session_core::placed::{ValuePlace, ValueWritten};
use wz_session_core::reassembly_dispatch::ChainPeers;
use wz_session_core::row_link::{RowGate, RowPlace};
use wz_session_core::runtime_cell::WordCell;
#[cfg(any(feature = "group", feature = "listen"))]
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

/// The record of a link over the transport of `T` its owner holds in its row and steps itself
/// ([`TransportState::place_link`]), with no loop and no runtime of its own: it stages its
/// fragments in what the engine names ([`TransportFaces::LinkStage`]).
pub type LinkRecordOf<T, P> = LinkRecord<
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

/// A connection taken from a port the session listens on: its link, the row of the endpoint the
/// port is stated for, and the port's row in the list the session listens on.
#[cfg(feature = "listen")]
pub type AcceptedOf<T> = (MadeOf<T>, Option<usize>, usize);

/// What a face's row keeps of the session of a link over the transport of `T` it places itself
/// ([`PumpPlace::session`]).
pub type RowSessionOf<T> = RowSession<LinkRuntime<T>, LinkTime<T>>;

/// The session of a link as its owner's row keeps it: the cell of the link's actions, and apart
/// from it the session's kernel the actions reach by a reference that counts nothing
/// (`TransportState::place_actions`). Dropped whole, the two go in the order they are declared:
/// the kernel holds nothing of the cell, and the actions' drop reaches no kernel. Laid out so too
/// (`repr(C)`; `peer_row`, "Lines"): the kernel ends in what each send reads and the cell starts
/// with it. The kernel of a face a second link joins is held by both links' actions and may
/// outlive the cell of the link the face came up on, so with `transport-multilink` the two are
/// dropped apart as well (`RowSession::drop_cell`, `RowSession::drop_kernel`).
#[repr(C)]
pub struct RowSession<R: SessionRuntime, T: TimeSource> {
    kernel: SessionCore<R, T>,
    cell: ActionsCell<R, T>,
}

/// What the cell of a link's actions holds: the actions, and beside them the link's own state,
/// which the actions reach by a reference that counts nothing, as they reach the session's kernel
/// beside the cell ([`RowSession`]). The cell's drop drops the two in the order they are
/// declared, the actions first, whose drop reaches no half.
///
/// Laid out as declared (`repr(C)`), the actions first (`peer_row`, "Lines").
#[repr(C)]
pub struct ActionsCell<R: SessionRuntime, T: TimeSource> {
    actions: SessionLinkActions<R, T>,
    link: LinkState<R>,
    /// The actions reach `link`, a field of this same value, by a reference that counts nothing:
    /// the value is written in its place and never moved, and a borrow of it as a whole, its
    /// drop's, must not take that field from the reference.
    _pinned: core::marker::PhantomPinned,
}

/// A link over the network of `T` written in the place its owner keeps it in, owned there.
pub type PlacedOf<T> = PlacedBody<BodyOf<T>, CountOf<T>>;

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
/// on, and the engine's records of a face and of a group it joined (`group`), each group at
/// a place of the face table whose kind is a group's, holding no face record.
pub trait TransportFaces {
    /// The clock the session's links run on.
    type Clock: ClockSource + 'static;
    /// How the session's runtime locks the values it lends each link's session; the actions of
    /// each link hold their halves beside them, in their own cell (`PlacedHalves`).
    type Lock: LockKind<Halves = PlacedHalves>;
    /// The network the session's links, ports and groups are opened on.
    type Links: SessionLinks<<Self::Lock as LockKind>::LinkCount> + 'static;
    /// The parts of one face's row.
    type Face: PeerLink<
        <Self::Lock as LockKind>::LinkCount,
        Pump = <Self::Links as SessionLinks<<Self::Lock as LockKind>::LinkCount>>::Pump,
        Dial = Dial<<Self::Links as SessionLinks<<Self::Lock as LockKind>::LinkCount>>::Dial>,
    >;
    /// The table the engine keeps its faces in by their places: one face alone for a session that
    /// only dials, a place for each face for one that takes faces beside it; each place's row
    /// holds the dial under way of its face.
    type Places: FacePlaces<Self::Face, <Self::Lock as LockKind>::LinkCount>;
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

/// A face's dial over the network of `T`.
pub type DialOf<T> = Dial<<<T as TransportFaces>::Links as SessionLinks<CountOf<T>>>::Dial>;

/// What owns a link a face's dial over the network of `T` made, as the face's record holds it
/// (`PeerLink::MadeBy`).
pub type MadeOf<T> = <<T as TransportFaces>::Face as PeerLink<CountOf<T>>>::MadeBy;

/// The value a link over the network of `T` is in the place its holder hands its opens.
pub type BodyOf<T> = <<T as TransportFaces>::Links as SessionLinks<CountOf<T>>>::Body;

/// The session's table of its faces, each place holding the face's record beside its row, which
/// the supervisor and the transport are handed to read a face by its place.
pub type FaceRowsOf<T> = <T as TransportFaces>::Places;
/// The transport of a group the network of `T` joins (`SessionLinks::Group`).
#[cfg(feature = "group")]
pub type GroupTransportOf<T> = <<T as TransportFaces>::Links as SessionLinks<CountOf<T>>>::Group;
/// What the drive loop pumps for a link over the network of `T`.
type PumpOf<T> = <<T as TransportFaces>::Links as SessionLinks<CountOf<T>>>::Pump;

/// A group endpoint read into what its joins are opened from, once, at the session's open
/// ([`GroupPlan::read`]): the endpoint as written, whose text the group's fields are
/// views of, so the plan is the group's one copy of it, and the statement made for it
/// (`link-settings`), so no join of the group reads its text again.
#[cfg(feature = "group")]
#[derive(Debug, Clone)]
pub struct GroupPlan {
    locator: GroupLocator,
    /// What the session states of the group beside its endpoint, which its joins carry.
    options: crate::group_transport::GroupOptions,
    #[cfg(feature = "link-settings")]
    stated: LinkSettings,
}

#[cfg(feature = "group")]
impl GroupPlan {
    /// Read the group endpoint `endpoint` into the plan its joins are opened from: the endpoint as
    /// written, the one copy of its text, read once for every stack (`parse_group_locator`), what
    /// the session states of the group beside it (`options`), and the statement made for it
    /// (`link-settings`). A member's link is reported by the endpoint the group was joined by, in
    /// a row of `GROUP_ROW_LEN` bytes, which holds the bound of every kind the build joins: the
    /// reading refuses an endpoint past its kind's bound before the group is joined, so no row of
    /// this engine is held on the heap. Refused with why; the caller, which knows which of the
    /// session's groups it handed, names it.
    pub fn read(
        endpoint: &str,
        options: crate::group_transport::GroupOptions,
        #[cfg(feature = "link-settings")] stated: LinkSettings,
    ) -> Result<Self, Refusal> {
        let locator = parse_group_locator(endpoint, PairRule::OF_THE_BUILD)
            .map_err(Refusal::GroupEndpoint)?;
        Ok(Self {
            locator,
            options,
            #[cfg(feature = "link-settings")]
            stated,
        })
    }

    /// The group's endpoint, read: its text as written is [`GroupLocator::endpoint`].
    pub fn locator(&self) -> &GroupLocator {
        &self.locator
    }

    /// Name `name` where the group's endpoint names its interface
    /// ([`UdpGroup::name_iface`](wz_session_core::group_locator::UdpGroup::name_iface)): whether it
    /// does.
    pub fn name_iface(&mut self, name: &str) -> bool {
        self.locator
            .udp_mut()
            .is_some_and(|group| group.name_iface(name))
    }

    /// The statement made for the group's endpoint, which states nothing where none was made.
    #[cfg(feature = "link-settings")]
    pub fn stated(&self) -> &LinkSettings {
        &self.stated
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
    pub admission: PlacedAdmission,
    /// The key-wire form of each link the session opens: the session's, and the one stated for an
    /// endpoint apart from it (`key-wire-forms`).
    #[cfg(feature = "key-wire-forms")]
    pub key_forms: LinkKeyForms,
    /// What a link the session opens states apart from the session's, by where the config lists the
    /// endpoint it was dialled to, taken on or joined on (`link-settings`).
    #[cfg(feature = "link-settings")]
    pub link_settings: RowStatements,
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

/// What the making of a link's session is handed beside the link and its parameters
/// ([`TransportState::place_wire`]): the namespace it is made in, and what it borrows of
/// the session's driver (the set whose runtime the session runs on, its source of entropy, its
/// clock and the deadlines of its handshake).
pub struct WireMaking<'a, C: ClockSource + 'static, N: CountKind = OneTask> {
    /// The namespace the link's session is made in, which it keeps for its life
    /// (`wz_session_core::session_actions::HalvesMaking::made_in`).
    pub made_in: MadeIn,
    /// The set whose runtime the link's session runs on.
    pub local: &'a CoopLocalSet<C>,
    /// The session's one source of entropy, which every link's handshake draws from.
    pub entropy: &'a mut SessionEntropy<N>,
    /// The session's clock.
    pub clock: &'a CoopTime<C>,
    /// The deadlines of the link's handshake, where the session's config keeps them; the whole
    /// bound of a dialled one is the life's of its face, and none is read here.
    pub timeouts: &'a SessionTimeouts,
}

/// What a link the session places itself is opened as ([`TransportState::place_wire`]): the
/// face it serves, the role of its handshake, the endpoint it was dialled to or taken on, and the
/// node it was dialled for.
pub struct OpenedAs<'e> {
    /// The face the link serves.
    pub face: FaceId,
    /// The role of the link's handshake.
    pub role: SessionRole,
    /// The endpoint the link was dialled to or taken on; none for one taken on a port that states
    /// none.
    pub endpoint: Option<MadeOn<'e>>,
    /// The node the link was dialled for, whose zid its InitAck must carry, or the link closes
    /// before its Open, as upstream's dial of a node it found
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    /// `// Check if the expected_zid matches the peer's ZID`); `None` for a link dialled for no
    /// node, and for one taken on a port.
    pub node: Option<crate::faces::NodeZid>,
    /// Whether the link is the dial role's, which dials for a session with the node it reaches and
    /// yields at its InitAck to an established link to that node
    /// (`wz_session_core::link_admission::LinkAdmission::open_dial_role`).
    pub dial_role: bool,
}

/// Where the session of a link its owner steps itself is built ([`TransportState::place_wire`]).
pub struct PumpPlace<'p, T: TransportFaces> {
    /// The place the link's record is built in, which its owner drops it in.
    pub place: &'p mut MaybeUninit<LinkRecordOf<T, LinkOf<T>>>,
    /// What the pump's receive stages its fragments in ([`TransportFaces::LinkStage`]): where it
    /// looks for the Router its owner lends it for each step, a place of the face the link serves,
    /// which no other face's pump looks in, so a pump reaches its own face's Router alone while
    /// another thread steps another face's; or the link's own buffers, written in the pump.
    pub stage: T::LinkStage,
    /// The word of the owner's row the link keeps its due in, where the owner reads its links'
    /// dues from its rows for its one wait (`wz_session_core::due_word`); `None`, the link's own.
    pub due: Option<DueLend<DueWordOf<T>>>,
    /// The word of the owner's row the room the link promises is counted in, which outlives the
    /// link and every permit of its promises (`wz_session_core::promise_word`); `None`, a link
    /// whose promises hold nothing.
    #[cfg(wz_room_promises)]
    pub promises: Option<wz_session_core::promise_word::PromiseLend>,
    /// What is left of the session's close, which a send that waits in the link gives up by
    /// (`wz_session_core::close_time`); `None`, a link no close is made beside a send of.
    #[cfg(wz_close_time)]
    pub close_time: Option<wz_session_core::close_time::CloseTimeLend>,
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
pub struct RowLend<'g, T: TransportFaces> {
    /// [`PumpPlace::due`].
    pub due: Option<DueLend<DueWordOf<T>>>,
    /// [`PumpPlace::promises`].
    #[cfg(wz_room_promises)]
    pub promises: Option<wz_session_core::promise_word::PromiseLend>,
    /// [`PumpPlace::close_time`].
    #[cfg(wz_close_time)]
    pub close_time: Option<wz_session_core::close_time::CloseTimeLend>,
    /// [`PumpPlace::session`].
    pub session: NonNull<RowSessionOf<T>>,
    /// [`PumpPlace::gate`].
    pub gate: &'g RowGate<DueWordOf<T>>,
}

/// The place of the parameters of the kernel of the session a row lends at `session`
/// (`RowLend::session`), the rest of the kernel zero: the making of the row's link writes them
/// there, as its one value of them, and its statements over them where they lie; the kernel is made
/// around them ([`TransportState::place_actions`]).
///
/// # Safety
/// `session` is the place of a whole [`RowSession`] that holds nothing, which nothing else reaches
/// for `'p`. Its row was made in zeroed memory, and nothing wrote the place but the sessions made
/// in it since.
#[inline(always)]
pub unsafe fn kernel_params<'p, T: TransportFaces>(
    session: NonNull<RowSessionOf<T>>,
) -> ValuePlace<'p, LentInitParams> {
    // SAFETY: the caller's contract; the kernel is a field of the session's place.
    unsafe { SessionCore::kept_params_place(core::ptr::addr_of_mut!((*session.as_ptr()).kernel)) }
}

/// Write what `stated`, a link's own statement, says of its offer over `params`, the session's,
/// where they lie: the actions and the handshake read them there.
// Out of line, as [`state_on`]: most links state nothing of their own, and the making of one runs
// neither body.
#[cfg(feature = "link-settings")]
#[inline(never)]
fn offer_stated(stated: &LinkSettings, params: &mut LentInitParams) {
    params.seq_num_res = stated.width(params.seq_num_res);
    params.batch_size = stated.batch(params.batch_size);
    params.lease_ms = stated.lease(params.lease_ms);
    // What a wait made inside the link's own send reads; one made apart from the link reads the
    // actions' ([`state_on`]).
    #[cfg(feature = "link-times")]
    {
        if let Some(wait_us) = stated.send_wait_us(params.lease_ms) {
            params.tx_queue.state_send_wait(wait_us);
        }
        if let Some(window_us) = stated.no_progress_us() {
            params.tx_queue.no_progress_us = Some(window_us);
        }
    }
    if let Some(per_lease) = stated.keep_alive() {
        params.keep_alive.per_lease = per_lease;
    }
}

/// Tell the actions of a link made with [`offer_stated`]'s parameters, which advertise the lease
/// `lease_ms`, what `stated` says that no parameter holds. The rule a second link to the node, gone
/// the other way, is judged by is read back by the supervisor as the link reaches its node.
#[cfg(feature = "link-settings")]
#[inline(never)]
fn state_on<T: TransportFaces>(
    stated: &LinkSettings,
    actions: &LinkHandle<T>,
    #[cfg(feature = "link-times")] lease_ms: u64,
) {
    if let Some(origin) = stated.initial_sn() {
        actions.state_initial_sn(origin);
    }
    if let Some(crossing) = stated.crossing() {
        actions.state_crossing(crossing);
    }
    if stated.unbatched() {
        actions.state_unbatched();
    }
    #[cfg(feature = "link-write-filter")]
    if let Some(filter) = stated.write_filter() {
        actions.state_write_filter(filter);
    }
    #[cfg(feature = "link-times")]
    {
        if let Some(wait_us) = stated.send_wait_us(lease_ms) {
            actions.state_send_wait(wait_us);
        }
        if let Some(window_us) = stated.no_progress_us() {
            actions.state_no_progress(window_us);
        }
    }
}

/// Write at `at` the actions of a link over the transport of `T` that send through `place`,
/// opened with `params` on `clock` in the namespace `made_in`, and beside them the two halves they
/// hold, the link's due kept in its owner's row where `due` lends one. The parameters lie in the
/// kernel's place already ([`kernel_params`]), which holds them from here.
///
/// # Safety
/// `at` is the place of a whole [`RowSession`], aligned and holding nothing but `params`, written
/// in its kernel ([`kernel_params`]), which stays where
/// it lies and whose values are dropped only once every handle on the actions is let go of: the
/// halves are written whole before the handles on them are made, the handles are kept by the
/// actions alone, and the place neither moves nor drops the halves while a handle on the actions
/// lives, the actions dropped before them.
// Always inlined: its one caller held these values in its own frame.
#[inline(always)]
unsafe fn write_actions<T: TransportFaces>(
    at: *mut RowSessionOf<T>,
    place: LinkPlaceOf<T>,
    (params, made_in): (ValueWritten<'_, LentInitParams>, MadeIn),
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
                }
                .made_in(made_in);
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

impl<R: SessionRuntime, T: TimeSource> RowSession<R, T> {
    /// The actions of the session at `at`.
    ///
    /// # Safety
    /// `at` holds a whole cell, which stays while the borrow lives.
    pub unsafe fn actions<'a>(at: NonNull<Self>) -> &'a SessionLinkActions<R, T> {
        // SAFETY: the caller's contract.
        unsafe { &*core::ptr::addr_of!((*at.as_ptr()).cell.actions) }
    }
}

/// A session's halves reached apart, by the face a second link joins: the link's actions bound to
/// the face's kernel, and each half dropped when its last holder goes.
#[cfg(feature = "transport-multilink")]
impl<R: SessionRuntime, T: TimeSource> RowSession<R, T> {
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
/// face's place keeps of it and what the session hands its reads to. The link's record lies in the
/// place its owner lent, its session not begun ([`LinkRecord::begin`]).
pub struct PlacedWire<T: TransportFaces, K: LinkCalls<T::Clock, T::Lock, StackLinkOf<T>, SinkOf<T>>>
{
    /// The session's half of the link.
    pub session: K::Session,
    /// What the owner waits on for the link's input, when its stack gives one, read off the link
    /// without the gates ([`SessionDatagramLink::input_wait`]).
    pub input_wait: Option<WaitOn>,
    /// What the owner waits on for room on the link, as [`Self::input_wait`].
    pub room_wait: Option<WaitOn>,
    /// The link in the owner's row, with the gate's place on it ([`PumpPlace::gate`]): the owner
    /// keeps it until no send holds the link, and lets the link go with it, its drop retiring the
    /// gate first.
    pub held: HeldOf<T>,
}

/// A link over the transport of `T` its owner keeps in its row ([`RowLink`]).
pub type HeldOf<T> = RowLink<BodyOf<T>, CountOf<T>, DueWordOf<T>>;

/// A link placed in its owner's row, owned where the owner keeps it ([`PlacedBody`]), with its
/// gate's place on it. Its drop retires the gate, while the gate still holds this link, before
/// the link is dropped where it lies, so no handle on the row resolves to its bytes after; the
/// owner lets it go only once every reference on the link its parts and its read held went.
pub struct RowLink<B: LinkBody<N>, N: CountKind, W: WordCell> {
    place: RowPlace<<B::Pump as SharedPump<N>>::Sink, W>,
    body: PlacedBody<B, N>,
}

impl<B: LinkBody<N>, N: CountKind, W: WordCell> RowLink<B, N, W> {
    /// The row's handle on the link.
    pub fn place(&self) -> RowPlace<<B::Pump as SharedPump<N>>::Sink, W> {
        self.place
    }

    /// The facts of the link, read behind the table of [`LinkReadiness`] alone, as the link's
    /// pump shares it ([`SharedPump::share`]): what a holder of the face's place reads, off the
    /// link the row holds, so the place keeps no handle of its own on them. The session's pump
    /// steps the same reference ([`TransportState::place_wire`]), and the session's calls
    /// (`LinkCalls`) have no place to put anything between them.
    pub fn facts(&self) -> &dyn LinkReadiness {
        // SAFETY: the pump is read here alone, while this owns the body it reads.
        let link = <B::Pump as SharedPump<N>>::share(unsafe { self.body.pump() });
        let facts = <<B::Pump as SharedPump<N>>::Link as DynLink>::ref_into_facts(link);
        // SAFETY: the link lies in the body this owns, which stays where it lies until this
        // drops, so it outlives the borrow of `self`.
        unsafe { &*CellRef::as_ptr(&facts) }
    }

    /// The link alone, its gate retired as this value's drop retires it: a caller that keeps the link
    /// where it lies past the hold of the row.
    pub fn into_body(self) -> PlacedBody<B, N> {
        let this = ManuallyDrop::new(self);
        this.place.retire();
        // SAFETY: `this` is never dropped nor read again, so the body moves out of it once.
        unsafe { core::ptr::read(&this.body) }
    }
}

impl<B: LinkBody<N>, N: CountKind, W: WordCell> Drop for RowLink<B, N, W> {
    fn drop(&mut self) {
        // The gate moves off the link before the link goes; a gate already moved on (the link
        // retired, or the next placed) is left as it is.
        self.place.retire();
    }
}

impl<T: TransportFaces> TransportState<T> {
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

    /// Dial the endpoint the life of the face at `at` dials, for the face, begun in its row and asked
    /// there once ([`LinkSupervisor::dial`]): the input its life takes.
    pub fn dial_endpoint<
        P: FacePlaces<T::Face, CountOf<T>>,
        H: MadeHold<BodyOf<T>, CountOf<T>, Made = MadeOf<T>>,
    >(
        &mut self,
        faces: &mut P,
        at: usize,
        row: usize,
        hold: &mut H,
    ) -> wz_session_core::link_life::LinkInput {
        let over = self.dial_over(EndpointAt::Dial(row));
        self.links.dial(faces, at, over, &self.endpoints, hold)
    }

    /// Begin `dial`, of the endpoint it names apart, before its face is made
    /// ([`LinkSupervisor::begin_dial`]): the link made in the call, or why none is begun; the caller
    /// names the endpoint in the refusal.
    pub fn begin_dial<H: MadeHold<BodyOf<T>, CountOf<T>, Made = MadeOf<T>>>(
        &self,
        dial: &mut DialOf<T>,
        hold: &mut H,
    ) -> Result<Option<MadeOf<T>>, Refusal> {
        let over = self.dial_over(EndpointAt::Named);
        self.links.begin_dial(dial, over, &self.endpoints, hold)
    }

    /// The stack a dial of the endpoint `at` is begun on: the one its statement names, where the
    /// links hold more than one (`link-settings`).
    fn dial_over(&self, at: EndpointAt) -> DialOver {
        #[cfg(not(feature = "link-settings"))]
        let _ = at;
        DialOver {
            #[cfg(feature = "link-settings")]
            carrier: self.link_settings.carrier_of(at),
        }
    }

    /// The actions of a link the session makes over `sink`, opened with `params` in the namespace
    /// `made_in` on `clock`, the
    /// two halves they hold (its own state and the session's kernel) and the gate every send of
    /// them resolves the link through, and what keeps the link while its session runs.
    ///
    /// The actions are written in the place the owner's row lends (`RowLend::session`), the
    /// kernel beside their cell, and sent through the row's gate. They reach the halves by
    /// references that count nothing, neither
    /// half is a value of a frame on the way to its place, and nothing on the link is counted: its
    /// owner is the hold, whose drop retires the gate before the link goes.
    /// The link holds no row of the session's admission yet: one with a handshake is given its
    /// own by its maker ([`Self::place_wire`]), and a group's, which has none to be asked in,
    /// holds none, since the rows are as many as the session's links to its peers.
    // Always inlined where a link's making is its one caller, which held these values in its own
    // frame; one body where a group's join is the other.
    #[cfg_attr(not(feature = "group"), inline(always))]
    #[cfg_attr(feature = "group", inline(never))]
    pub fn place_actions(
        &self,
        sink: PlacedOf<T>,
        (params, made_in): (ValueWritten<'_, LentInitParams>, MadeIn),
        clock: LinkTime<T>,
        row: RowLend<'_, T>,
    ) -> (HeldOf<T>, LinkHandle<T>) {
        let RowLend {
            due,
            #[cfg(wz_room_promises)]
            promises,
            #[cfg(wz_close_time)]
            close_time,
            session,
            gate,
        } = row;
        // The link counts what it promises in its row's word before any send can ask it.
        #[cfg(wz_room_promises)]
        if let Some(word) = promises {
            wz_session_core::link::BoxedLinkDriver::lend_promises(&*sink, word);
        }
        // Before any send can wait in the link.
        #[cfg(wz_close_time)]
        if let Some(word) = close_time {
            wz_session_core::link::BoxedLinkDriver::lend_close_time(&*sink, word);
        }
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
        let actions = unsafe {
            write_actions::<T>(at, place, (params, made_in), clock, due);
            CoopActions::of_place(NonNull::new_unchecked(core::ptr::addr_of_mut!(
                (*at).cell.actions
            )))
        };
        (RowLink { place, body: sink }, actions)
    }

    /// The offer of the link dialled to or taken on `endpoint` as `role`: the session's, with the
    /// QoS band and class the endpoint states (`prio`, `rel`) in place of the session's, on a
    /// session that offers the QoS transport (`session-extqos`). An endpoint that states neither
    /// gives a link that states neither, as upstream reads the metadata of the link's endpoint
    /// alone, and only where it offers QoS
    /// (`io/zenoh-transport/src/unicast/establishment/ext/qos.rs` @ `let metadata = endpoint.metadata();`).
    ///
    /// The endpoint of a link taken is its own source locator, not the listener's
    /// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
    /// `let endpoint = link.get_src().to_endpoint();`), which states nothing but the pipe's, which
    /// repeats the listener's metadata (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @
    /// `endpoint.metadata(),`), and that of QUIC's datagrams, which states their class
    /// (`io/zenoh-links/zenoh-link-quic_datagram/src/unicast.rs` @ `"rel=0"`). So a listener's
    /// band refuses no dialler: the link's is the one the dialler states.
    #[cfg(feature = "session-extqos")]
    fn offer_of(&self, endpoint: Option<&str>, role: SessionRole) -> SessionOffer {
        use wz_session_core::endpoint::Scheme;
        use wz_session_core::extqos::QosLinkState;
        use wz_session_core::reliability::Reliability;
        use wz_session_core::transport_mode::TransportMode;
        let qos_link = match endpoint {
            Some(endpoint) if self.offer.mode == TransportMode::Qos => {
                let view = wz_session_core::endpoint::read_endpoint(endpoint);
                // Every endpoint a link is made on was read by the reader of its text first
                // (`crate::locator_text`), which refuses one whose values do not read.
                let stated = wz_session_core::extqos::qos_link_from_metadata(view.metadata)
                    .ok()
                    .flatten();
                match (role, view.scheme) {
                    (SessionRole::Initiator, _) | (_, Scheme::Unixpipe) => stated,
                    (_, Scheme::Quic) => stated
                        .filter(|stated| stated.reliability == Some(Reliability::BestEffort))
                        .map(|stated| QosLinkState {
                            priorities: None,
                            ..stated
                        }),
                    _ => None,
                }
            }
            _ => None,
        };
        SessionOffer {
            qos_link,
            ..self.offer
        }
    }

    /// The statement the link dialled to or taken on `on` reads before its handshake, apart
    /// from the session's (`link-settings`): its endpoint's, and where it is dialled for `node`
    /// the statement made for that node read inside it ([`RowStatements::of_node`]), with what
    /// the endpoint's own config states where neither does ([`LinkSettings::read_endpoint_config`]).
    /// `None` for a link of no endpoint, and in a session that makes no statement for one whose
    /// endpoint's config is empty: a link that reads none runs none of what reads or applies one.
    #[cfg(feature = "link-settings")]
    #[inline(always)]
    fn link_settings_of(
        &self,
        on: Option<MadeOn<'_>>,
        node: Option<&crate::faces::NodeZid>,
    ) -> Option<LinkSettings> {
        let on = on.filter(|on| {
            !self.link_settings.is_empty()
                || !wz_session_core::locator_grammar::endpoint_config(on.text).is_empty()
        })?;
        let node: &[u8] = node.map_or(&[], |node| node);
        let mut stated = self.link_settings.of_node(Some(on.at), node);
        stated.read_endpoint_config(on.text);
        Some(stated)
    }

    /// The statement `Self::link_settings_of` reads for the endpoint to dial in `row`: one that
    /// states nothing where it reads none.
    #[cfg(feature = "link-settings")]
    pub fn dial_settings(&self, row: usize) -> LinkSettings {
        self.link_settings_of(Some(self.endpoints.on(EndpointRole::Dial, row)), None)
            .unwrap_or_default()
    }

    /// The statement [`Self::link_settings_of`] reads for the endpoint to listen on in `row`, as
    /// [`Self::dial_settings`] reads one to dial.
    #[cfg(all(feature = "link-times", feature = "listen"))]
    fn listen_settings(&self, row: usize) -> LinkSettings {
        self.link_settings_of(Some(self.endpoints.on(EndpointRole::Listen, row)), None)
            .unwrap_or_default()
    }

    /// The rule the tries of the port in `row` are paced by, where the session's ports' is
    /// `session`: its endpoint's, where that states the waits between them.
    // Out of line: the open's tries of a port and the ones after it read the one rule.
    #[cfg(all(feature = "link-times", feature = "listen"))]
    #[inline(never)]
    pub fn port_pace(
        &self,
        row: usize,
        session: wz_session_core::link_life::PaceRule,
    ) -> wz_session_core::link_life::PaceRule {
        session.of_endpoint(&self.listen_settings(row))
    }

    /// The rule the tries of the endpoint to dial in `row` are paced by, where the session's
    /// connects' is `session`, as [`Self::port_pace`] is a port's.
    #[cfg(all(feature = "link-times", feature = "listen"))]
    pub fn dial_pace(
        &self,
        row: usize,
        session: wz_session_core::link_life::PaceRule,
    ) -> wz_session_core::link_life::PaceRule {
        session.of_endpoint(&self.dial_settings(row))
    }

    /// What the life of a link dialled to `on` or taken on it reads of its statement (`link-settings`), the statement of `node`, the node it is dialled for,
    /// read inside it.
    // Out of line: the statement is read into this frame alone, and has gone when the caller goes
    // on to open a port, make a link or tell a face what the session holds.
    #[cfg(feature = "link-settings")]
    #[inline(never)]
    pub fn life_times(
        &self,
        on: MadeOn<'_>,
        node: Option<&crate::faces::NodeZid>,
    ) -> wz_session_core::link_settings::LifeTimes {
        self.link_settings_of(Some(on), node)
            .map_or_else(Default::default, |stated| stated.life_times())
    }

    /// The record of a link built in `place`, which its owner
    /// holds, steps itself and drops once no step of it is under way
    /// ([`LinkRecord::with_router_in`]). Its receive stages its fragments in `stage`, written in
    /// the transport's field. Its owner begins its session ([`LinkRecord::begin`]). `None` when
    /// it could not be written in its place.
    // Always inlined: its one caller holds these values in its own frame.
    #[inline(always)]
    pub fn place_link<'p, P>(
        &self,
        place: &'p mut MaybeUninit<LinkRecordOf<T, P>>,
        fields: LinkFields<T, P>,
        stage: T::LinkStage,
    ) -> Option<&'p mut LinkRecordOf<T, P>>
    where
        P: SessionDatagramLink + 'static,
    {
        LinkRecord::with_router_in(place, fields, |router| {
            crate::session_drive::MakeRouter::make_in(stage, router)
        })
    }

    /// Have the stack that joins the group `plan` names choose the interface its endpoint leaves to
    /// it (`#iface=auto`), and `plan` name it from here on
    /// ([`GroupJoiner::choose_interface`](crate::group_transport::GroupJoiner::choose_interface)):
    /// whether one was named.
    #[cfg(feature = "group")]
    pub fn choose_group_interface(&self, plan: &mut GroupPlan) -> bool {
        #[cfg(feature = "link-settings")]
        let carrier = plan.stated.carrier();
        let Some(group) = plan.locator.udp_mut() else {
            return false;
        };
        self.links.links().choose_group_interface(
            group,
            #[cfg(feature = "link-settings")]
            carrier,
        )
    }

    /// Open the link of the group `plan` names, read once at the session's open
    /// ([`GroupPlan::read`]): no join reads the endpoint's text again. `joined` is what the session's
    /// rows of groups say of the group `plan` names
    /// ([`JoinedGroup`](crate::group_transport::JoinedGroup)). The stack's refusal is
    /// answered as the stack gave it, so the halves reach the join that holds them in the one
    /// result the stack made them in.
    #[cfg(feature = "group")]
    // Out of line: the opening of the stack's sockets is the stack's, one body however the
    // session's join that asks for them is built.
    #[inline(never)]
    pub fn open_group(
        &self,
        plan: &GroupPlan,
        joined: &crate::group_transport::JoinedGroup<'_>,
    ) -> Result<GroupHalves<GroupTransportOf<T>>, LinkOpenError> {
        let endpoint = plan.locator.endpoint();
        // Over the stack its endpoint states, where the links hold more than one
        // (`link-settings`).
        // A group's session answers a member inside the read that delivered the ask, and a read
        // that held the transport its answer is sent on would refuse the answer: the stack joins a
        // group with its two halves apart.
        #[cfg(feature = "link-settings")]
        return self.links.links().open_group_on(
            endpoint,
            &plan.locator,
            plan.options,
            plan.stated.carrier(),
            joined,
        );
        #[cfg(not(feature = "link-settings"))]
        self.links
            .links()
            .open_group(endpoint, &plan.locator, plan.options, joined)
    }

    /// End the chains the peer `peer` of a link that is lost has under way in the session's Router:
    /// the Router the session's links share would otherwise splice the fragments of the peer's
    /// next link onto them. A session that keeps its Router apart ends them where it keeps it.
    pub fn end_peer_chains(&mut self, peer: &SessionZid) {
        self.router.abort_peer_chains(peer.as_slice());
    }

    /// Whether the session holds a transport, as zenoh-pico's `_z_transport_get_common` finds
    /// one: a face that stands, `faces_standing` being how many do as the session counts them (a
    /// link up and the session over it not seen to end, or a group joined), or a port it listens
    /// on (a peer's unicast transport stands before any peer comes; a port whose open is still
    /// under way does not listen yet, which the engine judges of a session with nothing to dial). A client whose router went away holds none until a dial of
    /// it succeeds again, nor does one whose router's session ended over a link not yet let go of:
    /// what it sends there reaches no session.
    pub fn holds_transport(&self, faces_standing: usize) -> bool {
        faces_standing != 0 || self.links.ports_listening()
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
    ///
    /// An endpoint that names its host (`listen-host-names`) is listened on at the first of the
    /// addresses the network answers for it that takes the port, as zenoh-pico's listener tries
    /// each (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
    /// `for (struct addrinfo *it = endpoint._iptcp; it != NULL; it = it->ai_next) {`) and zenoh's
    /// (`io/zenoh-links/zenoh-link-tcp/src/unicast.rs` @ `for da in addrs {`). Refused as the last
    /// address was, as a link not taken where the network answers none, and as a text that names no
    /// address where it resolves no name.
    #[cfg(feature = "listen")]
    pub fn listen_row(&mut self, row: usize) -> Result<(), TransportRefusal> {
        let refused =
            |why| TransportRefusal::Listen(EndpointRefusal::new(EndpointAt::Listen(row), why));
        let text = self.endpoints.listen_text(row);
        let links = self.links.links();
        // The stack the endpoint states resolves its host, where the links hold more than one.
        #[cfg(all(feature = "link-settings", feature = "listen-host-names"))]
        let carrier = self.link_settings.carrier_of(EndpointAt::Listen(row));
        // Asked of the links, so over a stack whose constant says it resolves no name the walk of a
        // host's addresses is no code.
        #[cfg(all(feature = "link-settings", feature = "listen-host-names"))]
        let resolves = links.resolves_on(carrier);
        #[cfg(not(all(feature = "link-settings", feature = "listen-host-names")))]
        let resolves = cfg!(feature = "listen-host-names") && links.resolves();
        let name = match read_listen_target(text, resolves) {
            Ok(DialTarget::At(at)) => {
                return self
                    .listen_at(row, at)
                    .map_err(|why| refused(Refusal::Link(why)));
            }
            Ok(DialTarget::Named(name)) => name,
            Err(why) => return Err(refused(Refusal::Locator(why))),
        };
        let mut walk = HostWalk::NONE;
        let mut next = walk.begin(name.link(), |found| {
            #[cfg(all(feature = "link-settings", feature = "listen-host-names"))]
            {
                links.resolve_on(carrier, &name, found)
            }
            #[cfg(not(all(feature = "link-settings", feature = "listen-host-names")))]
            links.resolve(&name, found)
        });
        // A host its network answers no address of now may be answered later, so the open's retry
        // follows it, as it follows a dial of one (`crate::dial`).
        let mut why = Refusal::Link(LinkOpenError::Refused.told_by(|| {
            wz_session_core::link::LinkCause::new(
                wz_session_core::link::LinkCauseKind::NameNotFound,
                0,
            )
        }));
        while let Some(at) = next {
            match self.listen_at(row, at) {
                Ok(()) => return Ok(()),
                Err(link) => why = Refusal::Link(link),
            }
            next = walk.next_locator();
        }
        Err(refused(why))
    }

    /// Listen at `at`, the locator of the endpoint the config lists in `row`.
    // Out of line: the address an endpoint states and each of a named host's go through this one
    // body, so an address is listened on with no room for a host's in the frame.
    #[cfg(feature = "listen")]
    #[inline(never)]
    fn listen_at(
        &mut self,
        row: usize,
        at: crate::session_drive::Locator,
    ) -> Result<(), LinkOpenError> {
        let endpoint = self.endpoints.listen_text(row);
        // The key-wire form and the settings of a link taken on the port are the ones stated for
        // its endpoint (`key-wire-forms`, `link-settings`), which the port names by its row.
        #[cfg(any(feature = "key-wire-forms", feature = "link-settings"))]
        let named = Some(row);
        #[cfg(not(any(feature = "key-wire-forms", feature = "link-settings")))]
        let named = None;
        // Over the stack its endpoint states, where the links hold more than one.
        #[cfg(feature = "link-settings")]
        {
            let carrier = self.link_settings.carrier_of(EndpointAt::Listen(row));
            self.links.listen_on(at, endpoint, row, named, carrier)
        }
        #[cfg(not(feature = "link-settings"))]
        self.links.listen(at, endpoint, row, named)
    }

    /// Where each port that listens is reached, as another node is told it
    /// (`LinkSupervisor::listening`): the end it is bound to with what its endpoint states.
    #[cfg(feature = "listen")]
    pub fn port_locators(&self) -> impl Iterator<Item = PortLocator<'_>> + '_ {
        self.links
            .listening_rows()
            .map(|(row, at)| PortLocator::of(at, self.endpoints.listen_text(row)))
    }

    /// End the handshake of the face at `at` that is over, and say why, `loss` being how its
    /// session's one record of the end reads (`LinkSupervisor::end_handshake`). Its
    /// task is told to stop, and ends in the session's next pass of its tasks; the face holds no
    /// link after.
    pub fn end_handshake(
        &mut self,
        faces: &mut FaceRowsOf<T>,
        at: usize,
        loss: Option<wz_session_core::transport_refusal::HandshakeLoss>,
    ) -> Refusal {
        Refusal::from(self.links.end_handshake(faces, at, loss))
    }

    /// The session of the link `opened` as face `face`, in `role`, dialled to or taken on
    /// `endpoint` and opened with `params`, the caller's one value of them, written in the kernel's
    /// place of the owner's row ([`kernel_params`]) with the endpoint's statements written over it
    /// there, built in `place`, which its owner holds
    /// and steps itself ([`Self::place_link`]): its actions placed with their
    /// halves in the owner's row and its pump behind the gates the session puts it behind
    /// (`calls`). What the session's tables keep of the link is the session's to do
    /// (`LinkCalls`). What the face's place keeps of the link, what the link's session hands its reads to, which the owner hands
    /// each step of the pump, and the pump. [`TransportRefusal::EntropyUnavailable`] when an
    /// acceptor's source is dry, since its binding would refuse every handshake;
    /// [`TransportRefusal::NoTask`] when the pump could not be built in its place. What the owner
    /// hands each step of the pump is written at `records`, where it keeps it, whole once this
    /// answers `Ok`, and dropped there, holding nothing, on a refusal.
    // Always inlined: its one caller is never inlined.
    #[inline(always)]
    pub fn place_wire<K>(
        &self,
        calls: &mut K,
        opened: PlacedOf<T>,
        opened_as: OpenedAs<'_>,
        params: ValueWritten<'_, LentInitParams>,
        making: WireMaking<'_, T::Clock, SharedOf<T>>,
        (place, records): (PumpPlace<'_, T>, ValuePlace<'_, K::Dispatch>),
    ) -> Result<PlacedWire<T, K>, TransportRefusal>
    where
        K: LinkCalls<T::Clock, T::Lock, StackLinkOf<T>, SinkOf<T>>,
    {
        let PumpPlace {
            place,
            stage,
            due,
            #[cfg(wz_room_promises)]
            promises,
            #[cfg(wz_close_time)]
            close_time,
            session,
            gate,
        } = place;
        let row = RowLend {
            due,
            #[cfg(wz_room_promises)]
            promises,
            #[cfg(wz_close_time)]
            close_time,
            session,
            gate,
        };
        let mut written = RowWritten::<T>(None);
        let OpenedAs {
            face,
            role,
            endpoint,
            node,
            dial_role,
        } = opened_as;
        #[cfg(not(any(
            feature = "link-settings",
            feature = "key-wire-forms",
            feature = "session-extqos"
        )))]
        let _ = endpoint;
        // SAFETY: the pump goes to its owner's row, and the link's owner to the hold beside it,
        // which outlives every read of the pump (`PlacedWire::held`).
        let pump = unsafe { opened.pump() };
        let sink = opened;
        let WireMaking {
            made_in,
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
        let stated = self.link_settings_of(endpoint, node.as_ref());
        // The endpoint's statements and the session's offer are written over the parameters where
        // they lie, in the kernel's place of the owner's row ([`kernel_params`]), so no value of
        // them is made here.
        #[cfg(any(feature = "link-settings", feature = "handshake-offer"))]
        let mut params = params;
        #[cfg(feature = "link-settings")]
        if let Some(stated) = &stated {
            offer_stated(stated, &mut params);
        }
        #[cfg(feature = "link-times")]
        let lease_ms = params.lease_ms;
        // The request-id resolution the session's offer states, in the parameters both the
        // InitSyn a link dials with and the InitAck a link it takes answers are written from.
        #[cfg(feature = "handshake-offer")]
        if let Some(req_id_res) = self.handshake_offer.req_id_res() {
            params.req_id_res = req_id_res;
        }
        // Bound hold first, so a refusal below drops the actions' handle before the link's hold,
        // whose retire reads the gate, and both before what was written in the row goes.
        let (held, actions) = self.place_actions(sink, (params, made_in), clock.clone(), row);
        // The link has its row of the session's admission before its handshake runs, which asks it
        // once the remote's zid is known. Under the session's policy of that name a second link to
        // a node the session holds is refused there, with nothing declared over it by either end,
        // and not closed after it came up. With the policy off only the dial role's link is
        // refused, and only by an established link to its node; each other link that ends its
        // handshake is a face of its own, as without the feature, where no link is asked about.
        // Every link has its row, the policy off included: the dial role's is refused by the links
        // the admission holds rows of, whichever way they went.
        #[cfg(feature = "link-admission")]
        {
            let dialled = matches!(role, SessionRole::Initiator);
            actions.install_placed_link_admission(self.admission, dialled, dial_role && dialled);
            // How many links the endpoint it was taken on holds at once, where that states so.
            #[cfg(feature = "link-capacity")]
            if let Some((EndpointAt::Listen(port), most)) = endpoint
                .map(|on| on.at)
                .zip(stated.as_ref().and_then(LinkSettings::max_links))
            {
                // A row is below `MAX_ADMIN_LOCATORS`, which a byte holds.
                actions.state_taken_on(u8::try_from(port).unwrap_or(u8::MAX), most);
            }
        }
        #[cfg(not(feature = "link-admission"))]
        let _ = dial_role;
        #[cfg(feature = "link-settings")]
        if let Some(stated) = &stated {
            state_on::<T>(
                stated,
                &actions,
                #[cfg(feature = "link-times")]
                lease_ms,
            );
        }
        if let Some(node) = node {
            actions.expect_peer_zid(node);
        }
        // A link taken on a listener answers the node its InitSyn names by the statement made for
        // that node, where one is made.
        #[cfg(all(feature = "link-settings", feature = "listen"))]
        if matches!(role, SessionRole::Acceptor) && self.link_settings.states_nodes() {
            let answers = self
                .link_settings
                .node_answers()
                .map_err(|_| TransportRefusal::NoTask(SpawnRefusal::HeapRefused))?;
            actions.answer_nodes_with(answers);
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
            let staged = actions.apply_offer(&self.offer_of(endpoint.map(|on| on.text), role));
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
        // One reference on the link, which the session's pump steps (`SharedPump::share`), read as
        // the type the stack's links are: the link a face reads too (`RowLink::facts`).
        let link = <PumpOf<T> as SharedPump<CountOf<T>>>::share(pump);
        #[cfg(feature = "key-wire-forms")]
        let key_form = Some(self.key_forms.form_of(endpoint.map(|on| on.at)));
        #[cfg(not(feature = "key-wire-forms"))]
        let key_form = None;
        calls.link_made(face, &actions, key_form);

        // What the session's read waits on for the link's input and its room.
        let (input_wait, room_wait) = (link.input_wait(), link.room_wait());
        // The last step that writes: nothing after it refuses the making.
        // Kept as the pair it is made as, so a refused making drops the records' handle on the
        // actions first, and both before the link's hold and what was written in the row.
        let made = calls.wire_parts(face, actions.clone(), records);
        let entropy = entropy.clone();
        // The whole bound of a dialled handshake is the life's of its face alone
        // (`LinkPhase::Handshaking`), stated for the endpoint or the session's: held here too
        // it falls due within a millisecond of the life's, and a turn that comes later than both
        // steps the link first, which then closes for a reason of this end's a handshake no one
        // answered. A bound stated for the endpoint holds the handshake of a link taken on it too,
        // and a bound of one of its exchanges ends it there.
        #[cfg(feature = "link-settings")]
        let stated = stated.as_ref();
        // Read last: a copy of the bounds made before a call would lie in this frame across it.
        let timeouts = SessionTimeouts {
            opening_ms: u64::MAX,
            #[cfg(feature = "link-settings")]
            accepting_inactivity_ms: stated.map_or(timeouts.accepting_inactivity_ms, |stated| {
                stated.handshake(timeouts.accepting_inactivity_ms)
            }),
            #[cfg(feature = "link-times")]
            phases: wz_session_core::session_timeouts::PhaseBounds {
                init_ms: stated.and_then(LinkSettings::init_phase_ms),
                open_ms: stated.and_then(LinkSettings::open_phase_ms),
            },
            ..*timeouts
        };
        let fields = PumpFields {
            link,
            actions,
            entropy,
            config: SessionDriveConfig {
                timeouts,
                role,
                max_iters: None,
            },
        };
        self.place_link(place, fields, stage)
            .ok_or(TransportRefusal::NoTask(SpawnRefusal::NoTaskCell))?;
        let (records, session) = made;
        records.keep();
        written.keep();
        Ok(PlacedWire {
            session,
            input_wait,
            room_wait,
            held,
        })
    }

    /// The next connection that waits on the ports the session listens on: first on the ports
    /// `found` marks, the lowest row first, each asked until it holds none, then from port `*at` on,
    /// with the row of the endpoint its port is stated for and the port's row in the list the session listens
    /// on, which names the link whatever ports broke before it. A port that had no socket or buffer
    /// for one just now is passed, and looked at again on the next step; one that is broken for
    /// good ([`Refusal::PortBroke`]), and one whose open, under way when the session listened, was
    /// refused, is answered as the [`TransportRefusal::Listen`] of its endpoint, which the session
    /// judges. `None` once every port was looked at.
    #[cfg(feature = "listen")]
    // Always inlined: its one caller held these values in its own frame.
    #[inline(always)]
    pub fn next_accepted<H: MadeHold<BodyOf<T>, CountOf<T>, Made = MadeOf<T>>>(
        &mut self,
        at: &mut usize,
        found: &mut PortsFound,
        hold: &mut H,
    ) -> Option<Result<AcceptedOf<T>, TransportRefusal>> {
        loop {
            let found_row = found.row();
            let accepted =
                match self
                    .links
                    .accept_at(found_row.unwrap_or(*at), found_row.is_some(), hold)
                {
                    Some(accepted) => accepted,
                    // A row past the ports' rows names no port of the session's.
                    None if found_row.is_some() => {
                        found.pass();
                        continue;
                    }
                    None => return None,
                };
            match accepted {
                Accepted::Link(opened, endpoint, row) => return Some(Ok((opened, endpoint, row))),
                Accepted::Idle if found_row.is_some() => found.pass(),
                Accepted::Idle => *at = at.saturating_add(1),
                Accepted::Broken(row) => {
                    return Some(Err(TransportRefusal::Listen(EndpointRefusal::new(
                        EndpointAt::Listen(row),
                        Refusal::PortBroke,
                    ))))
                }
                Accepted::Refused(row, why) => {
                    return Some(Err(TransportRefusal::Listen(EndpointRefusal::new(
                        EndpointAt::Listen(row),
                        Refusal::Link(why),
                    ))))
                }
            }
        }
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

    /// Whether a group's stack gives no wait for its input, so the group is looked at on its tick
    /// (`group`).
    #[cfg(feature = "group")]
    pub fn group_unwaited<'g>(groups: impl IntoIterator<Item = &'g GroupOf<T>>) -> bool {
        groups.into_iter().any(GroupRecord::unwaited)
    }

    /// What a read waits on for the input of each of `groups` whose session runs and whose stack
    /// gives a wait (`group`).
    #[cfg(feature = "group")]
    pub fn group_inputs<'g>(
        groups: impl IntoIterator<Item = &'g GroupOf<T>>,
    ) -> impl Iterator<Item = LinkWait> {
        groups.into_iter().filter_map(GroupRecord::input)
    }
}
