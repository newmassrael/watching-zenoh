// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The faces of a session as its driver holds them: each face's link and where it stands (up, in
//! its handshake, dialled, waiting to be dialled again, standing by), the dials under way, the
//! ports the session listens on, and the wait a read makes on all of them before it steps the
//! session.
//!
//! What a link means to the protocol (its handshake, what is declared over it, what its loss takes
//! with it) is the session's. A [`LinkSupervisor`] reads what has happened to a face's link as the
//! input of the face's life (`wz_session_core::link_life`), which decides what the session does
//! about it; it asks the session of a link only
//! what [`FaceSession`] names. So the driver owns the facts of the links (their tasks and their
//! waits) once, and the session owns what it declared over them once
//! (`docs/c-abi-architecture.md`, P1 and P2).
//!
//! Every table here is reserved when the supervisor is made, for as many faces, ports and waits as
//! the session's open admits, and none grows after: a face or a dial past the room is refused
//! (P3).

use alloc::vec::Vec;
use core::mem::{ManuallyDrop, MaybeUninit};
use core::ops::Deref;
use core::task::Waker;

use wz_session_core::bounded::Static;
use wz_session_core::bounded::{push_text, BoundedVec, Lent, OnUse, Storage};
use wz_session_core::caps;
use wz_session_core::close_reason::CloseReason;
use wz_session_core::driver_loop::DriverOutcome;
use wz_session_core::face_table::{self, FacePlace as CoreFacePlace, FaceTable, FaceUp};
#[cfg(feature = "listen")]
use wz_session_core::link_admission::{judge_second_link_by, SecondLink};
use wz_session_core::link_life::{LinkInput, LinkPhase, LinkRead, LinkRole, UnicastLink};
use wz_session_core::locator_directory::LocatorText;
#[cfg(feature = "listen")]
use wz_session_core::policy::LinkTieOrder;
#[cfg(feature = "resource-snapshot")]
use wz_session_core::resource_snapshot::{BuildMessageReading, BuildReceiveLedger};
use wz_session_core::session_zid::{SessionZid, ZID_MAX};
use wz_session_core::zid_hex::same_zid;

use crate::atomic::{fence, AtomicU32, Ordering};
use crate::dial::Begun;
#[cfg(feature = "dial-in-flight")]
use crate::dial::HostWalk;
use crate::link_cells::{CellRef, CountKind, FaceHeld, FaceParts, OneTask};
use crate::session_drive::{
    CloseTurn, DynLink, LinkReadiness, LinkWait, LinkWaits, OpenedLink, PendingDial,
    SessionDatagramLink, SessionLinks, SharedPump, WaitOn, LOOK_US,
};
#[cfg(feature = "listen")]
use crate::session_drive::{LinkListener, Locator, PortOpen};
use crate::stream_link::DialPeer;
use crate::sync::{FacePlace, Lend, LockKind, NextWord, PlaceHold, PlaceNext};
use crate::CoopLocalJoinHandle;
#[cfg(feature = "listen")]
use wz_session_core::link_life::RetryPace;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::transport_refusal::{EndpointAt, Refusal};

/// The number a session knows one of its faces by.
pub type FaceId = u64;

/// How long a read waits, at most, before it asks a dial under way again, in milliseconds: the
/// stack gives no wait for a connection being made, so the dial is looked at on this tick. A dial
/// answered between the session's steps is asked at each step instead
/// ([`PendingDial::answered_between_steps`]).
pub const DIAL_LOOK_MS: u64 = 1;

/// What the driver asks of the session's half of a link.
pub trait FaceSession {
    /// Whether the link's handshake has completed.
    fn established(&self) -> bool;

    /// The node the link reaches, as far as the link knows it; `None` before it is told. Read in
    /// place: a link is taken, and its node asked, after the session's open.
    fn node(&self) -> Option<SessionZid>;

    /// Whether the link reaches the node `zid`: its node told, and the same zid as `zid`. Read in
    /// place where the link keeps its node, so a scan of the faces for a node copies none of them.
    fn reaches(&self, zid: &[u8]) -> bool {
        self.node()
            .is_some_and(|node| same_zid(node.as_slice(), zid))
    }

    /// Whether this node dialled the link, as opposed to taking it off a port: what two links to
    /// one node are told apart by (`LinkSupervisor::read_node`). Read once the link names its
    /// node. Only a session that takes links off a port has two to tell apart.
    #[cfg(feature = "listen")]
    fn dialled(&self) -> bool;

    /// Whether the link ran the multilink extension with its node: two links to one node that
    /// both did are links of one session, which its join takes or closes, not two links to choose
    /// between (`LinkSupervisor::read_node`). Read once the link is established. The provided
    /// form says none did.
    #[cfg(all(feature = "listen", feature = "transport-multilink"))]
    fn joins(&self) -> bool {
        false
    }

    /// The link ends: an established peer is told so, behind everything the link holds, which
    /// it writes as far as its stream takes it within its close's wait before its stream ends
    /// (`SessionLinkActions::end_link`). A link told already ([`Self::tell_end`]) is told
    /// nothing again.
    fn end(&self);

    /// Tell an established peer the link ends, and leave its drain to whoever ends it: its Close
    /// goes behind everything the link holds, and no data frame opens on the link after it
    /// (`SessionLinkActions::tell_link_end`). The link writes them in its close's turns
    /// ([`FaceWire::close_turn`]), and waits for nothing here. A link told already is told
    /// nothing again, so each turn of its close may tell it.
    fn tell_end(&self);

    /// The reason this end staged for the link's Close, once it staged one
    /// (`SessionLinkActions::close_reason`): a Close its peer sent stages none.
    fn close_reason(&self) -> Option<CloseReason>;

    /// Why the link's session ended, once it was told why (`SessionLinkActions::end_cause`). The
    /// provided form tells nothing: a handle that reads its link's facts apart from its session
    /// leaves the cause to the read that steps the session.
    fn end_cause(&self) -> wz_session_core::link::LinkCause {
        wz_session_core::link::LinkCause::UNSTATED
    }

    /// Whether the link's session closed its transport whole rather than lost it with the link
    /// (`SessionLinkActions::closed_whole`). The provided form says not, as [`Self::end_cause`]
    /// tells nothing.
    fn closed_whole(&self) -> bool {
        false
    }

    /// What a wait over the link's input found in its stack, `ready` or not, or, `true`, that the
    /// session's links moved since ([`LinkSupervisor::links_moved`]). Told only of a link its
    /// owner waits on. A link whose step passes over a stack that gave nothing reads it again once
    /// told `true`, so a step reads only the stacks a wait found input in. The provided form
    /// keeps nothing: the link is read at every step.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn input_seen(&self, ready: bool) {
        let _ = ready;
    }

    /// `resource-snapshot` — what the link's receive path has counted: its transport messages and
    /// how they were spaced, cumulative. Required, so no session of a link is left out of the
    /// session's reading by a provided zero.
    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> BuildMessageReading;

    /// `link-loss-count` — what the session handed the link and the link did not carry
    /// ([`LinkLoss`]), `None` where it could not be read: provided as that, for a session that
    /// keeps no such count.
    #[cfg(feature = "link-loss-count")]
    fn link_loss(&self) -> Option<LinkLoss> {
        None
    }

    /// Offer again the batches the session's conduits keep because the link had no room to begin
    /// them (`SessionLinkActions::offer_kept`): told once the link has written what it owed its
    /// stack, which may have been what stood in their way ([`FaceWire::write_owed_now`]). The
    /// provided form keeps nothing: a session whose sends never wait on a frame of its link.
    fn offer_kept(&self) {}
}

/// A handle on what one link's session counts (`resource-snapshot`: what its receive path
/// counted; `link-loss-count`: what the link did not carry), which the session's record of
/// the link keeps apart from the link's place ([`PlacedLink::counted_by`]): read with no lend of
/// the place, so a place another holder has, or one already emptied, still reads what the link
/// counted, and the session's reading neither falls for a moment nor loses a link it lets go of.
#[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
pub trait MessageCount {
    /// What the link's receive path has counted, cumulative.
    #[cfg(feature = "resource-snapshot")]
    fn reading(&self) -> BuildMessageReading;

    /// What the session handed the link and the link did not carry.
    #[cfg(feature = "link-loss-count")]
    fn loss(&self) -> LinkLoss;
}

/// What a session handed one link and the link did not carry (`link-loss-count`), both counts
/// read at once.
#[cfg(feature = "link-loss-count")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkLoss {
    /// The frames the link did not write, counted over its transmit half's whole life, which a
    /// reconnect on the same half does not end.
    pub frames: u64,
    /// The network messages the session accepted for the link and did not put on the wire in the
    /// link's current life, for any cause on the session's side, a message sent in fragments
    /// counted once.
    pub messages_this_life: u64,
}

/// What the session's record of a face keeps of what the link placed at the face counts
/// ([`FaceRecord::Placed`]), read with nothing of the link's place held: the reading the session
/// retires a link it lets go of by (`resource-snapshot`), and what the link lost
/// (`link-loss-count`).
pub trait LinkCounts {
    /// What the link's receive path has counted, cumulative.
    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> BuildMessageReading;

    /// What the session handed the link and the link did not carry, `None` where it could not be
    /// read: provided as that, for a record that keeps no such count.
    #[cfg(feature = "link-loss-count")]
    fn link_loss(&self) -> Option<LinkLoss> {
        None
    }
}

/// `resource-snapshot` — what the link placed at a face, as `link` holds it, has counted, while
/// it holds one: a link counts from the moment it is put in, its handshake included, until it is
/// let go of.
#[cfg(feature = "resource-snapshot")]
fn counted<W: LinkCounts, D>(link: &Link<W, D>) -> Option<BuildMessageReading> {
    link.placed().map(LinkCounts::message_reading)
}

/// One face as the session keeps it: the face's number and its link, beside whatever else the
/// session keeps of the face. The supervisor reads and replaces the link alone, and reads the
/// link's wire off what the record keeps of it ([`PlacedWire`]).
pub trait FaceRecord<N: CountKind = OneTask>: 'static {
    /// What the face keeps of its link while the link is up or in its handshake: what the session
    /// owns of it ([`PlacedLink`]), the link's parts lying apart from the session's state, or, for
    /// a record whose link lies in it, the link's wire itself.
    type Placed: LinkCounts + PlacedWire;

    /// What the drive loop pumps for the face's link, which a dial under way makes, and how
    /// whatever reads the link shares it ([`SharedPump`]): a dial answers with the two handles
    /// on the link, and the sink's type is the one the pump names.
    type Pump: SharedPump<N>;

    /// A dial under way of the face's link ([`SessionLinks::Dial`]).
    type Dial: PendingDial<Self::Pump, N>;

    /// The face's row of the session core, which its place holds beside the record: the face's
    /// number and the life of its link lie there.
    type Row: 'static;

    /// What the face's watchers are still to be told of it, which its place holds beside the
    /// record and the row.
    type Told: 'static;

    /// The number of the face, read off its row `row`.
    fn id(&self, row: &Self::Row) -> Option<FaceId>;

    /// The face's link.
    fn link(&self) -> &Link<Self::Placed, Self::Dial>;

    /// The face's link, to replace.
    fn link_mut(&mut self) -> &mut Link<Self::Placed, Self::Dial>;

    /// The life of the face's link, in its row `row`: where it stands, the one state of it the
    /// session keeps.
    fn life<'a>(&'a self, row: &'a Self::Row) -> Option<&'a UnicastLink>;

    /// The life of the face's link, in its row `row`, to give an input.
    fn life_mut<'a>(&'a mut self, row: &'a mut Self::Row) -> Option<&'a mut UnicastLink>;

    /// Whether the face holds the departure of its lost link untold to the session's watchers of
    /// its faces, as its place's told mark `told` says: the dial role's face dials again only once
    /// it does not, so its one place never holds the next arrival beside that departure. A record
    /// whose faces nothing watches holds none, the provided answer.
    #[cfg(feature = "connectivity")]
    fn owes_departure(&self, told: &Self::Told) -> bool {
        let _ = told;
        false
    }

    /// What a look at the face reads of the departure of its lost link
    /// ([`UnicastLink::read_departure`]): the input that dials the dial role's face again.
    #[cfg(feature = "connectivity")]
    fn read_departure(&self, row: &Self::Row, told: &Self::Told) -> LinkInput {
        self.life(row).map_or(LinkInput::Tick, |life| {
            life.read_departure(|| self.owes_departure(told))
        })
    }

    /// What the face keeps of its link while the link is established, whether or not the session's
    /// sends go through it: what a duty of the link itself, its lease and its keep-alive, is done
    /// over.
    fn established(&self, row: &Self::Row) -> Option<&Self::Placed> {
        if self
            .life(row)
            .is_some_and(|life| life.phase() == LinkPhase::Up)
        {
            self.link().placed()
        } else {
            None
        }
    }

    /// What the face keeps of its link while it is established: a face whose link the session's
    /// sends go through. A record whose established link the sends do not go through, one that
    /// carries another record's face, answers `None`; the provided answer is every established
    /// link's.
    fn up(&self, row: &Self::Row) -> Option<&Self::Placed> {
        self.established(row)
    }

    /// The wire of the face's link while it is up ([`Self::up`]).
    fn up_wire(&self, row: &Self::Row) -> Option<<Self::Placed as PlacedWire>::Wire<'_>> {
        self.up(row).map(PlacedWire::wire)
    }

    /// The wire of the face's link while it is established ([`Self::established`]).
    fn established_wire(&self, row: &Self::Row) -> Option<<Self::Placed as PlacedWire>::Wire<'_>> {
        self.established(row).map(PlacedWire::wire)
    }
}

/// What a face's record keeps of its placed link ([`FaceRecord::Placed`]), read as the link's wire:
/// a view of the place of the row the link was placed from ([`PlacedLink`]), or, for a record whose
/// link lies in it, the link itself. Read off the record alone, so a walk that reads its faces'
/// links carries nothing of its own beside the walk.
pub trait PlacedWire {
    /// The wire of the link, as a read borrows it.
    type Wire<'w>: FaceWire
    where
        Self: 'w;

    /// The wire of the link the record keeps as `self`.
    fn wire(&self) -> Self::Wire<'_>;
}

/// What the supervisor reads of a face's link while it is up or in its handshake, and how it ends
/// it: the session's half of it ([`FaceSession`]), the end of its session ([`LinkEnd`]), and
/// what its owner waits on for its input and its room.
pub trait FaceWire: FaceSession {
    /// Whether the link's session has ended.
    fn finished(&self) -> bool;

    /// End the link's session, whatever it is doing.
    fn abort(&self);

    /// Whether the link holds input it has already taken from its stack.
    fn holds_input(&self) -> bool;

    /// Whether the link owes its stack the rest of a frame it was handed.
    fn owes_write(&self) -> bool;

    /// [`Self::owes_write`] as a holder of the face's place tells it as it lets go: `None`
    /// while another holder has the link's send half, which tells its own write
    /// ([`SessionDatagramLink::owes_write_if_free`]). The provided form answers
    /// [`Self::owes_write`].
    fn owes_write_if_free(&self) -> Option<bool> {
        Some(self.owes_write())
    }

    /// Whether the link has input in its stack it cannot read until another link gives a receive
    /// buffer back.
    fn waits_for_buffer(&self) -> bool;

    /// Whether the link's reader owes its peer answers the link had no room for: it is waited on for
    /// its room as well as its input, its read going on meanwhile. The provided form is a link
    /// whose reader never owes so.
    fn waits_for_room(&self) -> bool {
        false
    }

    /// What a wait for the link's input waits on, when its stack gives one.
    fn input_wait(&self) -> Option<WaitOn>;

    /// What a wait for room on the link waits on, when its stack gives one.
    fn room_wait(&self) -> Option<WaitOn>;

    /// How long until the link is to be stepped whatever input comes
    /// ([`SessionDatagramLink::step_due_ms`]): what bounds a wait on its input. The provided form
    /// is a link with no timer of its own.
    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    fn step_due_ms(&self) -> Option<u64> {
        None
    }

    /// Have the link write what it owes its stack, as far as the stack takes it now, and then its
    /// session offer the batches its conduits keep behind it ([`FaceSession::offer_kept`]).
    fn write_owed_now(&self);

    /// What a read's wait reads of the link ([`WireLook`]), in one look: a handle whose every
    /// read takes a hold of the link's place reads the three facts under one hold.
    fn look(&self) -> WireLook {
        if self.holds_input() {
            WireLook::HoldsInput
        } else if self.waits_for_buffer() {
            WireLook::WaitsForBuffer
        } else if self.waits_for_room() {
            WireLook::WaitsForRoom
        } else if self.owes_write() {
            WireLook::OwesWrite
        } else {
            WireLook::Quiet
        }
    }

    /// Tell an established peer the link ends ([`FaceSession::end`]); a link not established
    /// is told nothing.
    fn close(&self) {
        if self.established() {
            self.end();
        }
    }

    /// Tell an established peer the link ends, its drain left to the close's turns
    /// ([`FaceSession::tell_end`]); a link not established is told nothing.
    fn tell_close(&self) {
        if self.established() {
            self.tell_end();
        }
    }

    /// One turn, at `now_us` on the clock of whoever ends the link, of the close of a link told
    /// it ends ([`Self::tell_close`]): the batches the session's conduits keep are offered to the
    /// link, which writes what it owes as far as its stack takes it now and ends its stream's
    /// sending half once all is written or its stack has taken none of it for its close's wait
    /// (`SessionDatagramLink::close_turn`). A link the tell did not reach (its place was held
    /// then) is told by its first turn, so no turn writes a link's end without its Close before
    /// it. A link not established was told nothing, and its close has nothing to write.
    fn close_turn(&self, now_us: u64) -> CloseTurn;
}

/// What a read's wait reads of a link ([`FaceWire::look`]): the first of these that holds, in
/// the order the wait takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireLook {
    /// The link holds input it has already taken from its stack: the read waits for nothing.
    HoldsInput,
    /// Its stack holds input it cannot read until another link gives a receive buffer back.
    WaitsForBuffer,
    /// Its reader stopped reading it until the link has room for what the reader owes it: waited
    /// on for its room alone, its input left in the stream ([`ReadFacts::reads_stopped`]).
    StoppedForRoom,
    /// Its reader owes answers it had no room for: waited on for its room as well as its input.
    WaitsForRoom,
    /// It owes its stack the rest of a frame: waited on for its room as well as its input.
    OwesWrite,
    /// None of these: waited on for its input alone.
    Quiet,
}

/// How a face's owner tells that the session of a link ended, and ends it ([`Wire`]). A
/// link whose session runs as a task of the session's set ends with its task ([`TaskEnd`]); a
/// link whose session its owner steps itself ends as the owner's last step of it said, and is
/// let go of by the owner once no step of it is under way.
pub trait LinkEnd {
    /// Whether the link's session has ended.
    fn finished(&self) -> bool;

    /// End the link's session, whatever it is doing. One a step of its owner is running ends
    /// once that step has returned.
    fn abort(&self);
}

/// The end of a link whose session runs as a task of the session's set: the task's handle.
pub type TaskEnd = CoopLocalJoinHandle<DriverOutcome>;

impl LinkEnd for TaskEnd {
    fn finished(&self) -> bool {
        self.is_finished()
    }

    fn abort(&self) {
        CoopLocalJoinHandle::abort(self);
    }
}

/// One link of a face: the session's half of it (`S`), how its session ends (`E`, [`LinkEnd`]),
/// the facts of the link the session's step reads ([`LinkReadiness`]), and what its owner waits on for
/// its input and its room, read off the link when it is made. It reads as the session's half
/// (`Deref`): what the session sends over the link is that half's. The link is kept behind the
/// table of its facts alone: a face never steps it, so the entries only a step reaches (the
/// receive among them) are not kept alive by the face. The link is read through a reference
/// that counts nothing, while its owner lives.
pub struct Wire<S, E = TaskEnd, N: CountKind = OneTask> {
    session: S,
    end: E,
    link: CellRef<dyn LinkReadiness, N>,
    input: Option<WaitOn>,
    room: Option<WaitOn>,
}

/// Whether `link` has input in its stack it cannot read until another link gives a receive buffer
/// back (`SessionDatagramLink::waits_for_buffer`): never in a build that only dials, whose links
/// read into buffers of their own.
fn waits_for_buffer<L: ?Sized + LinkReadiness>(link: &L) -> bool {
    #[cfg(feature = "session-unicast-accept")]
    {
        link.fact_waits_for_buffer()
    }
    #[cfg(not(feature = "session-unicast-accept"))]
    {
        let _ = link;
        false
    }
}

impl<S, E: LinkEnd, N: CountKind> Wire<S, E, N> {
    /// The link whose session half is `session`, ended by `end`: `link` is what the session's
    /// step reads, behind whatever gates the session put on it, as the type the stack's links are
    /// read as (`L`), kept here behind the table of its facts; `input_wait` and `room_wait` are
    /// what its owner waits on for its input and its room, read off the link without the gates
    /// ([`SessionDatagramLink::input_wait`], [`SessionDatagramLink::room_wait`]).
    pub fn over<L: ?Sized + DynLink>(
        session: S,
        end: E,
        link: CellRef<L, N>,
        input_wait: Option<WaitOn>,
        room_wait: Option<WaitOn>,
    ) -> Self {
        Self {
            session,
            end,
            link: L::ref_into_facts(link),
            input: input_wait,
            room: room_wait,
        }
    }

    /// Whether the link's session has ended ([`LinkEnd::finished`]).
    pub fn finished(&self) -> bool {
        self.end.finished()
    }

    /// End the link's session ([`LinkEnd::abort`]).
    pub fn abort(&self) {
        self.end.abort();
    }

    /// Whether the link holds input it has already taken from its stack.
    pub fn holds_input(&self) -> bool {
        self.link.fact_holds_input()
    }

    /// Whether the link owes its stack the rest of a frame it was handed.
    pub fn owes_write(&self) -> bool {
        self.link.fact_owes_write()
    }

    /// What a wait for room on the link waits on, when its stack gives one.
    pub fn room_wait(&self) -> Option<WaitOn> {
        self.room
    }
}

impl<S, E, N: CountKind> Deref for Wire<S, E, N> {
    type Target = S;

    fn deref(&self) -> &S {
        &self.session
    }
}

impl<S: FaceSession, E, N: CountKind> FaceSession for Wire<S, E, N> {
    fn established(&self) -> bool {
        self.session.established()
    }

    fn node(&self) -> Option<SessionZid> {
        self.session.node()
    }

    fn reaches(&self, zid: &[u8]) -> bool {
        self.session.reaches(zid)
    }

    #[cfg(feature = "listen")]
    fn dialled(&self) -> bool {
        self.session.dialled()
    }

    #[cfg(all(feature = "listen", feature = "transport-multilink"))]
    fn joins(&self) -> bool {
        self.session.joins()
    }

    fn end(&self) {
        self.session.end();
    }

    fn tell_end(&self) {
        self.session.tell_end();
    }

    fn close_reason(&self) -> Option<CloseReason> {
        self.session.close_reason()
    }

    fn end_cause(&self) -> wz_session_core::link::LinkCause {
        self.session.end_cause()
    }

    fn closed_whole(&self) -> bool {
        self.session.closed_whole()
    }

    #[cfg(any(feature = "listen", feature = "group"))]
    fn input_seen(&self, ready: bool) {
        self.session.input_seen(ready);
    }

    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> BuildMessageReading {
        self.session.message_reading()
    }

    #[cfg(feature = "link-loss-count")]
    fn link_loss(&self) -> Option<LinkLoss> {
        self.session.link_loss()
    }

    fn offer_kept(&self) {
        self.session.offer_kept();
    }
}

impl<S: FaceSession, E: LinkEnd, N: CountKind> FaceWire for Wire<S, E, N> {
    fn finished(&self) -> bool {
        self.end.finished()
    }

    fn abort(&self) {
        self.end.abort();
    }

    fn holds_input(&self) -> bool {
        self.link.fact_holds_input()
    }

    fn owes_write(&self) -> bool {
        self.link.fact_owes_write()
    }

    fn owes_write_if_free(&self) -> Option<bool> {
        self.link.fact_owes_write_if_free()
    }

    fn waits_for_buffer(&self) -> bool {
        waits_for_buffer(&*self.link)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.input
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.room
    }

    // The link writes what it owes first: the session's kept batches wait behind it.
    fn write_owed_now(&self) {
        self.link.fact_write_owed_now();
        self.session.offer_kept();
    }

    // Told first, which a link told already ignores: a link whose place another thread held at the
    // tell would otherwise be drained and ended with no Close. The kept batches are offered next:
    // they stand ahead of the Close the session handed over behind them, so a link that took all
    // it held before them has not written its Close.
    fn close_turn(&self, now_us: u64) -> CloseTurn {
        if !self.session.established() {
            return CloseTurn::Ended;
        }
        self.session.tell_end();
        self.session.offer_kept();
        self.link.fact_close_turn(now_us)
    }

    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    fn step_due_ms(&self) -> Option<u64> {
        self.link.fact_step_due_ms()
    }
}

/// A face's link through which the session's half of the link is lent to a send: the session
/// itself where the face's record holds it ([`Wire`]), or a try of the place that holds it apart
/// from the session's state ([`SiteWire`]). The send is `Send`, since the place may be one another
/// thread lent last, and it is never waited for.
pub trait LendsSession: FaceWire {
    /// The session's half of the link.
    type Session;

    /// `f` on the session when it is reached now; [`Lend::Held`], with `f` not run, while
    /// another holder has the link's place, and [`Lend::Empty`] while the place holds no session.
    fn try_session<U: Send>(&self, f: impl FnOnce(&Self::Session) -> U + Send) -> Lend<U>;
}

impl<S: FaceSession, E: LinkEnd, N: CountKind> LendsSession for Wire<S, E, N> {
    type Session = S;

    fn try_session<U: Send>(&self, f: impl FnOnce(&S) -> U + Send) -> Lend<U> {
        Lend::Lent(f(&self.session))
    }
}

/// A record whose link lies in it counts through the link's session.
impl<S: FaceSession, E, N: CountKind> LinkCounts for Wire<S, E, N> {
    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> BuildMessageReading {
        self.session.message_reading()
    }

    #[cfg(feature = "link-loss-count")]
    fn link_loss(&self) -> Option<LinkLoss> {
        self.session.link_loss()
    }
}

/// The parts of one face's link that the face's place holds ([`FaceSite`]), read as the link's
/// wire while the link is up or in its handshake.
pub trait WireParts: FaceParts {
    /// The wire the parts hold.
    type Wire: FaceWire;

    /// The parts' wire, while they hold one.
    fn wire(&self) -> Option<&Self::Wire>;

    /// What the record of the parts' link keeps of what the link counts
    /// ([`PlacedLink::counted_by`]).
    #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
    type Count: MessageCount;
}

/// Parts of a face's link that a send writes through a part of their own (the actions' send path
/// and the link's sink), apart from the part a read borrows: what a send held as a value writes
/// ([`FaceSite::hold_send`]).
pub trait SendParts: WireParts {
    /// The part a send writes.
    type Tx;

    /// The part a send writes of these parts.
    fn tx(&mut self) -> &mut Self::Tx;
}

/// The bit of a site's next change that is its link's close: told through the wire's own close
/// ([`FaceWire::close`]), so why the link closes is the wire's to say, and nowhere else.
const NEXT_CLOSE: u8 = 1;

/// The bit of a site's next change that lets go of the parts the place holds, as the face's link
/// goes.
const NEXT_EMPTY: u8 = 1 << 1;

/// The bits of a site's next change.
const NEXT_CARRIED: u8 = NEXT_CLOSE | NEXT_EMPTY;

/// The bit of a site's word that is a sender's ask to be told as the place is let go of
/// ([`FaceSite::ask_room`]): no change of the place, so a holder's take of it leaves the bit, and
/// whichever holder lets go next tells it ([`FaceSite::tell_asked`]).
const NEXT_ROOM: u8 = 1 << 2;

/// The word a face's place locked as `K`'s are keeps its next change in ([`PlaceNext`]).
type NextOf<K> = <<K as LockKind>::PlaceLock as PlaceNext>::Next;

/// A face's place for the parts of its link, apart from the session's state, and the next change
/// of it that a holder of a lock the place's holder may wait for (the session's) made while
/// another held the place: the link's close, or its parts let go of. The change is written here,
/// beside the place, and never handed to the caller to make later: whichever holder takes the
/// place next carries it out, as it takes the place and again as it lets go, so each change is
/// made once, by one holder, and no holder writes on a link let go of. A link's parts are put in
/// under a hold of the place taken for that ([`Self::hold_for_placing`]), never left as a change.
/// Beside the place lie the facts of its link that are read with no lend of it ([`SiteFacts`]),
/// cleared whenever the place is given a link or emptied of one, by whoever holds the face's read.
pub struct FaceSite<K: LockKind, P: WireParts> {
    place: FacePlace<K, FaceHeld<P>>,
    /// The place's next change: [`NEXT_CLOSE`] and [`NEXT_EMPTY`].
    next: NextOf<K>,
    /// What the link the place holds is read to be, apart from the place.
    facts: SiteFacts,
    /// What a sender that found the place held is woken by as the holder lets go
    /// ([`Self::watch_room`]); its ask is [`NEXT_ROOM`] in `next`. Locked by a lock of the place's
    /// own kind, apart from the place: the sender sets it and a holder on another thread wakes it,
    /// with no lock of the session's between them.
    waker: wz_host_sync::in_place::Mutex<Option<Waker>, K::PlaceLock>,
}

impl<K: LockKind, P: WireParts> FaceSite<K, P> {
    /// A place that holds no parts yet, with no change left to it.
    pub fn empty() -> Self {
        Self {
            place: FacePlace::empty(),
            next: NextWord::new(),
            facts: SiteFacts::new(),
            waker: wz_host_sync::in_place::Mutex::const_new(
                <K::PlaceLock as wz_host_sync::ConstRawMutex>::INIT,
                None,
            ),
        }
    }

    /// The facts of the place's link that are read with no lend of the place.
    pub fn facts(&self) -> &SiteFacts {
        &self.facts
    }

    /// Put `parts` in the place, as the face's link is made, and answer the parts it held. What
    /// was left to the link the place held is not the new link's, nor is what it was read to be.
    pub fn hold(&self, parts: FaceHeld<P>) -> Option<FaceHeld<P>> {
        let held = self.place.with_place(|place| {
            self.next.clear(NEXT_CARRIED);
            self.facts.clear();
            place.replace(parts)
        });
        self.tell_room();
        held
    }

    /// Put the parts `make` makes in the place, as the face's link is placed, waiting for whatever
    /// holds it now: the placing of a form whose place no other thread holds, made under the one
    /// hold the take of the place is. The parts it held go where they lie, under the hold, and what
    /// was left to the place goes, as does what the last link was read to be.
    pub fn fill(&self, make: impl FnOnce() -> FaceHeld<P>) {
        self.place.with_place(|place| self.fill_held(place, make));
        self.tell_room();
    }

    /// Put the parts `make` makes in `place`, the place the caller holds ([`Self::fill`]).
    #[inline(always)]
    fn fill_held(&self, place: &mut Option<FaceHeld<P>>, make: impl FnOnce() -> FaceHeld<P>) {
        self.next.clear(NEXT_CARRIED);
        self.facts.clear();
        *place = Some(make());
    }

    /// Take the parts out of the place, as the face goes; `None` when it held none. The facts of
    /// the link go with it, and what was left to it.
    pub fn take(&self) -> Option<FaceHeld<P>> {
        let held = self.place.with_place(|place| {
            self.next.clear(NEXT_CARRIED);
            self.facts.clear();
            place.take()
        });
        self.tell_room();
        held
    }

    /// Lend the parts to `f`, waiting for whatever holds the place now ([`FacePlace::with_place`]),
    /// the change left to the place carried out as the lend takes it and as it lets go. `None`,
    /// with `f` not run, while the place holds no parts, or the change let them go.
    pub fn lend<U>(&self, f: impl FnOnce(&mut FaceHeld<P>) -> U) -> Option<U> {
        let answer = self.place.with_place(|place| self.carried_around(place, f));
        self.let_go();
        answer
    }

    /// Tell the place's facts what a write through `held`, the parts lent from this site, begun
    /// at `mark` ([`SiteFacts::write_mark`]), left: whether the link owes its stack a write now
    /// ([`SiteFacts::wrote`]). Every holder that may write the link tells it as it lets go;
    /// nothing is told while the read has the link's send half, as its step's tell follows
    /// (`told_owes`).
    #[inline]
    pub fn tell_written(&self, mark: WriteMark, held: &mut FaceHeld<P>) {
        if let Some(owes) = held.lend(|parts| told_owes(parts)) {
            self.facts.wrote(mark, owes);
        }
    }

    /// [`Self::lend`] that waits for nothing ([`FacePlace::try_with_place`]).
    pub fn try_lend<U>(&self, f: impl FnOnce(&mut FaceHeld<P>) -> U) -> Lend<U> {
        let answer = match self
            .place
            .try_with_place(|place| self.carried_around(place, f))
        {
            None => Lend::Held,
            Some(None) => Lend::Empty,
            Some(Some(answer)) => Lend::Lent(answer),
        };
        // A try that found the place held let go of nothing: a sender's ask is its holder's to
        // tell, and told here it would ring the watcher back to a place still held.
        if matches!(answer, Lend::Held) {
            self.after_let_go();
        } else {
            self.let_go();
        }
        answer
    }

    /// `f` on the parts `place` holds, which the caller holds lent from this site, with the
    /// change left to the place carried out before it, so `f` reaches no link let go of, and after
    /// it, so a change left while `f` ran is made as the holder lets go.
    #[inline(always)]
    fn carried_around<U>(
        &self,
        place: &mut Option<FaceHeld<P>>,
        f: impl FnOnce(&mut FaceHeld<P>) -> U,
    ) -> Option<U> {
        self.carry_next(place);
        let answer = place.as_mut().map(f);
        self.carry_next(place);
        answer
    }

    /// Close the link: at once when the place is free now, else by its holder as it lets go. Two
    /// closes left before one is made are told as one.
    fn close_or_next(&self) {
        self.leave(NEXT_CLOSE);
    }

    /// Let go of the parts the place holds, as the face's link goes, where the caller holds a lock
    /// a holder of the place may wait for (the session's), so it waits for nothing: at once when
    /// the place is free now, else by whichever holder has it, as it lets go, the calling thread's
    /// own hold included. No holder writes on the link after: one that takes the place later lets
    /// the parts go as it takes it. The parts are dropped where they lie, under the hold, so a part
    /// whose drop tried the place would find it held rather than reach the parts it is part of.
    pub fn empty_or_next(&self) {
        self.leave(NEXT_EMPTY);
    }

    /// Leave `bits` of the next change to the place, and carry them out now where it is free.
    fn leave(&self, bits: u8) {
        self.next.add(bits);
        // Made by this try where the place is free, else by its holder as it lets go: the fence
        // of each orders this try against the holder's look after it let go
        // (`Self::after_let_go`), so the change is never left with neither to make it. The
        // read-modify-write above does not: a try that fails is a plain load, which it lets be
        // made before its write is seen. A place with no parts has no link to make it to.
        Self::fence_waits();
        if self
            .place
            .try_with_place(|place| self.carry_next(place))
            .is_some()
        {
            self.tell_room();
        }
    }

    /// The fence between a write of the place's word and a try of the place, and between a let go
    /// of the place and a look at the word: nothing in a kind whose values no other thread
    /// reaches.
    #[inline(always)]
    fn fence_waits() {
        if FacePlace::<K, FaceHeld<P>>::WAITS {
            fence(Ordering::SeqCst);
        }
    }

    /// Whether a change is left to the place for its next holder.
    #[cfg(test)]
    fn holds_next(&self) -> bool {
        self.next.get_ordered() & NEXT_CARRIED != 0
    }

    /// The place held for a placing of a link, waiting for whatever holds it now: taken before a
    /// lock a holder of the place may wait for (the session's), so the placing made under that
    /// lock lets the last link's parts go and puts the next link's in with no try and no wait. The
    /// change left to the place is carried out as it is taken.
    pub fn hold_for_placing(&self) -> SitePlacing<'_, K, P> {
        let mut hold = self.place.hold_place();
        self.carry_next(&mut hold);
        SitePlacing {
            site: self,
            hold: ManuallyDrop::new(hold),
        }
    }

    /// [`Self::hold_for_placing`] that waits for nothing: `None` while another thread holds the
    /// place or the calling thread is inside a hold of it ([`FacePlace::try_with_place`]).
    pub fn try_hold_for_placing(&self) -> Option<SitePlacing<'_, K, P>> {
        let mut hold = self.place.try_hold_place()?;
        self.carry_next(&mut hold);
        Some(SitePlacing {
            site: self,
            hold: ManuallyDrop::new(hold),
        })
    }

    /// Carry out the change left to the place, which the caller holds as `place`. Only the look
    /// at the word is inline.
    // The read may miss a change another thread leaves as it is made: that change came after this
    // look, as one left between the look and the let go does, and the holder's look as it lets go
    // (`Self::after_let_go`) is what makes either, its fence ordering it against the leaver's try
    // whatever this read saw.
    #[inline(always)]
    fn carry_next(&self, place: &mut Option<FaceHeld<P>>) {
        if self.next.get() & NEXT_CARRIED != 0 {
            self.carry_late(place);
        }
    }

    /// The change [`Self::carry_next`] found: the close first, through the parts' wire, then the
    /// let go of the parts, dropped where they lie under the hold, so a part whose drop tried the
    /// place would find it held. Out of line and cold: a change is left only where a holder of the
    /// session's lock found the place held.
    #[cold]
    #[inline(never)]
    fn carry_late(&self, place: &mut Option<FaceHeld<P>>) {
        let next = self.next.clear(NEXT_CARRIED);
        let Some(held) = place.as_mut() else {
            return;
        };
        if next & NEXT_CLOSE != 0 {
            close_held(held, &self.facts);
        }
        if next & NEXT_EMPTY != 0 {
            self.facts.clear();
            *place = None;
        }
    }

    /// What a holder does as it lets go of the place: the look for a change left meanwhile
    /// ([`Self::after_let_go`]), then the tell of a sender that found the place held and asked for
    /// its room ([`Self::ask_room`]), after the look's fence, so the ask and the let go are ordered.
    #[inline]
    fn let_go(&self) {
        self.after_let_go();
        self.tell_asked();
    }

    /// Make a change left after the holder looked and before it let go: neither the holder, which
    /// looked before the change, nor its leaver, whose try found the place held, would make it.
    #[inline]
    fn after_let_go(&self) {
        // A kind whose values no other thread reaches has no such window: the holder's own last
        // look runs after everything its thread did under the hold, and the let go after it, so
        // a change its thread left while it held the place was made by that look.
        if !FacePlace::<K, FaceHeld<P>>::WAITS {
            return;
        }
        self.look_after_let_go();
    }

    /// The look of [`Self::after_let_go`] of a kind whose values other threads reach. Out of line:
    /// every hold of a site makes it as it lets go, and the fence it begins with outweighs the
    /// call, which keeps one body rather than one in each lend.
    #[inline(never)]
    fn look_after_let_go(&self) {
        // Orders the holder's let go before its look, and the leaver's change before its try: one
        // of the two sees the other's write, so a change is never left with neither to make it.
        fence(Ordering::SeqCst);
        if self.next.get_ordered() & NEXT_CARRIED != 0 {
            self.carry_after();
        }
    }

    /// The try that makes a change found after the holder let go ([`Self::after_let_go`]). Out of
    /// line and cold: every hold of a site looks at the word as it lets go, and only a change left
    /// in that window takes the place again.
    #[cold]
    #[inline(never)]
    fn carry_after(&self) {
        let _ = self.place.try_with_place(|place| self.carry_next(place));
    }
}

impl<K: LockKind, P: WireParts> FaceSite<K, P> {
    /// Have the place wake `waker` once a sender that found it held asks for its room
    /// ([`Self::ask_room`]) and the holder lets go, or stop waking the one it has when given
    /// `None`: the notice a sender that holds messages for the face needs in place of a timer, as a
    /// link with a queue tells its room. One waker per place; a second call replaces the first. It
    /// is woken on the thread that let go, holding nothing of the place.
    pub fn watch_room(&self, waker: Option<Waker>) {
        *self.waker.lock() = waker;
    }

    /// Ask to be told, through the waker [`Self::watch_room`] set, as the place's holder lets go:
    /// what a sender whose try found the place held ([`Lend::Held`]) calls. A holder that let go
    /// between that try and this ask looked before the ask was written, so the place is tried here
    /// once the ask is: free, the watcher is told at once; held, its holder tells it as it lets go,
    /// the fence of each ordering the ask against the other's let go. A try inside the calling
    /// thread's own hold finds the place held, and that hold tells it as it lets go.
    pub fn ask_room(&self) {
        self.next.add(NEXT_ROOM);
        Self::fence_waits();
        if self
            .place
            .try_with_place(|place| self.carry_next(place))
            .is_some()
        {
            self.let_go();
        }
    }

    /// [`Self::tell_asked`] after a let go that made no look of its own (a placing's, a leave's),
    /// behind the fence the look would have made where another thread may ask.
    fn tell_room(&self) {
        Self::fence_waits();
        self.tell_asked();
    }

    /// Wake the watcher where a sender asked, as a holder of the place lets go: read after the
    /// holder's fence. Only the look at the word is inline, as [`Self::carry_next`]'s is.
    #[inline(always)]
    fn tell_asked(&self) {
        if self.next.get() & NEXT_ROOM != 0 {
            self.wake_asked();
        }
    }

    /// The ask [`Self::tell_asked`] found: taken once, the waker woken with its lock let go of.
    /// Out of line and cold: every let go of a site looks at the word, and only a sender whose
    /// try found the place held asks, so the take of the waker is one body, not one in each lend.
    #[cold]
    #[inline(never)]
    fn wake_asked(&self) {
        if self.next.clear(NEXT_ROOM) & NEXT_ROOM == 0 {
            return;
        }
        let waker = Option::clone(&self.waker.lock());
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// The place of a face's link held for a placing ([`FaceSite::hold_for_placing`]): the last
/// link's parts let go of and the next link's put in under one hold, so no holder of the place
/// reaches it between, and the change left to the place carried out as the hold lets go.
pub struct SitePlacing<'a, K: LockKind, P: WireParts> {
    site: &'a FaceSite<K, P>,
    /// Let go of in the placing's drop, once the change left meanwhile is made.
    hold: ManuallyDrop<PlaceHold<'a, K, FaceHeld<P>>>,
}

impl<K: LockKind, P: WireParts> SitePlacing<'_, K, P> {
    /// Let go of the parts the place holds, as the last link goes: dropped where they lie, under
    /// the hold, so a part whose drop tried the place would find it held. The facts of the link go
    /// with it, and what was left to it.
    pub fn empty(&mut self) {
        self.site.next.clear(NEXT_CARRIED);
        self.site.facts.clear();
        let place: &mut Option<FaceHeld<P>> = &mut self.hold;
        *place = None;
    }

    /// Put the parts `make` makes in the place, as the face's link is placed: the parts it held go
    /// where they lie, and what was left to the place goes, as does what the last link was read to
    /// be.
    pub fn fill(&mut self, make: impl FnOnce() -> FaceHeld<P>) {
        let place: &mut Option<FaceHeld<P>> = &mut self.hold;
        self.site.fill_held(place, make);
    }
}

impl<K: LockKind, P: WireParts> Drop for SitePlacing<'_, K, P> {
    fn drop(&mut self) {
        let place: &mut Option<FaceHeld<P>> = &mut self.hold;
        self.site.carry_next(place);
        // SAFETY: the hold is let go of here alone, once, and is not reached after: the placing is
        // being dropped.
        unsafe { ManuallyDrop::drop(&mut self.hold) };
        self.site.let_go();
    }
}

impl<K: LockKind, P: SendParts> FaceSite<K, P> {
    /// A send on the link as a value ([`SiteSend`]): a hold of the parts that waits for whatever
    /// holds the place now and carries out the change left to the place as it takes it and as it
    /// drops, as a lend of them does. `None` while the place holds no parts.
    ///
    /// # Safety
    ///
    /// What [`FaceHeld::lend`]'s `Send` bounds keep is the caller's to keep while it holds the
    /// send: no handle on a cell of the link made from the send part outlives the send, and no
    /// handle made outside the parts is put into them.
    // Out of line, as the send's drop is: every operation's hold of a face and every leg of a
    // publish take the place through this one body.
    #[inline(never)]
    pub unsafe fn hold_send(&self) -> Option<SiteSend<'_, K, P>> {
        let mut held = self.place.hold_place();
        self.carry_next(&mut held);
        if held.is_none() {
            drop(held);
            self.let_go();
            return None;
        }
        // Taken once the place is held, so the count it marks is of the writes before this one.
        let mark = self.facts.write_mark();
        Some(SiteSend {
            site: self,
            held: ManuallyDrop::new(held),
            mark,
        })
    }

    /// [`Self::hold_send`] that waits for nothing ([`FacePlace::try_hold_place`]): the send,
    /// [`Lend::Empty`] while the place holds no parts, and [`Lend::Held`] while another thread
    /// holds the place or the calling thread is inside a hold of it.
    ///
    /// # Safety
    ///
    /// As [`Self::hold_send`].
    pub unsafe fn try_hold_send(&self) -> Lend<SiteSend<'_, K, P>> {
        let Some(mut held) = self.place.try_hold_place() else {
            return Lend::Held;
        };
        self.carry_next(&mut held);
        if held.is_none() {
            drop(held);
            self.let_go();
            return Lend::Empty;
        }
        let mark = self.facts.write_mark();
        Lend::Lent(SiteSend {
            site: self,
            held: ManuallyDrop::new(held),
            mark,
        })
    }
}

/// A send on a face's link held as a value ([`FaceSite::hold_send`]): the parts, held until the
/// send drops, and the change left to the place meanwhile carried out as it lets go, as a lend of
/// them carries it out.
pub struct SiteSend<'a, K: LockKind, P: SendParts> {
    site: &'a FaceSite<K, P>,
    /// Let go of in the send's drop, once the change left meanwhile is made.
    held: ManuallyDrop<PlaceHold<'a, K, FaceHeld<P>>>,
    /// The count of the link's writes as the send took the place ([`FaceSite::tell_written`]).
    mark: WriteMark,
}

impl<K: LockKind, P: SendParts> SiteSend<'_, K, P> {
    /// The send part; `None` only for parts the place no longer holds, which a hold never finds.
    pub fn tx(&mut self) -> Option<&mut P::Tx> {
        let place: &mut Option<FaceHeld<P>> = &mut self.held;
        // SAFETY: what a lend's `Send` bounds keep is the holder's to keep while it holds the send
        // (`FaceSite::hold_send`'s contract).
        place
            .as_mut()
            .map(|parts| unsafe { parts.parts_mut() }.tx())
    }
}

impl<K: LockKind, P: SendParts> Drop for SiteSend<'_, K, P> {
    // Out of line: every send held as a value lets the place go through this one body.
    #[inline(never)]
    fn drop(&mut self) {
        let place: &mut Option<FaceHeld<P>> = &mut self.held;
        if let Some(parts) = place.as_mut() {
            self.site.tell_written(self.mark, parts);
        }
        self.site.carry_next(place);
        // SAFETY: the hold is let go of here alone, once, and is not reached after: the send is
        // being dropped.
        unsafe { ManuallyDrop::drop(&mut self.held) };
        self.site.let_go();
    }
}

/// Close the link of the parts `held` holds, through their wire ([`FaceSite::carry_next`]). Out
/// of line and cold: a close is left only where the place was found held, so every hold of a site
/// keeps inline only its look at the word.
#[cold]
#[inline(never)]
// A close writes the link (it tells the peer), so what it left owed is told to the site's facts as
// a send's is (`FaceSite::tell_written`).
fn close_held<P: WireParts>(held: &mut FaceHeld<P>, facts: &SiteFacts) {
    let mark = facts.write_mark();
    let owes = held.lend(move |parts| {
        if let Some(wire) = parts.wire() {
            wire.close();
        }
        told_owes(parts)
    });
    if let Some(owes) = owes {
        facts.wrote(mark, owes);
    }
}

/// What a holder of the parts `parts` tells the place's facts of the writes it made through them
/// ([`SiteFacts::wrote`]): whether their link owes its stack a write, nothing owed where they hold
/// no link, and `None`, nothing to tell, while another holder has the link's send half
/// ([`FaceWire::owes_write_if_free`]): that holder tells what it left.
fn told_owes<P: WireParts>(parts: &P) -> Option<bool> {
    parts
        .wire()
        .map_or(Some(false), FaceWire::owes_write_if_free)
}

/// What the read of a face's link tells of it ([`SiteFacts::tell`]) as it last stepped the link's
/// receive: what a view of the face's place ([`SiteWire`]) reads of the link with no lend of the
/// place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadFacts {
    /// Whether the link's handshake has completed ([`FaceSession::established`]).
    pub established: bool,
    /// Whether the link holds input it has already taken from its stack
    /// ([`FaceWire::holds_input`]).
    pub holds_input: bool,
    /// Whether the link's stack holds input it cannot read until another link gives a receive
    /// buffer back ([`FaceWire::waits_for_buffer`]).
    pub waits_for_buffer: bool,
    /// Whether the link's reader owes answers it had no room for ([`FaceWire::waits_for_room`]).
    pub waits_for_room: bool,
    /// Whether the link's reader stopped reading it until it has room for what the reader owes
    /// it: the Requests it read past those answers fill what the reader keeps of them, and what
    /// follows stays in the stream, so the link is waited on for its room alone.
    pub reads_stopped: bool,
    /// The Close the link's session staged ([`FaceSession::close_reason`]), as the session's word
    /// of it (`CloseReason::word_of`), zero for none: carried on as the word, and read as a reason
    /// only where it is read ([`Self::close_reason`]).
    pub close_word: u64,
}

/// The bit of a read's word that is its link's establishment ([`ReadFacts::established`]).
const READ_ESTABLISHED: u32 = 1;
/// The bit of a read's word that is the input its link holds ([`ReadFacts::holds_input`]).
const READ_HOLDS_INPUT: u32 = 1 << 1;
/// The bit of a read's word that is its link's wait for a buffer
/// ([`ReadFacts::waits_for_buffer`]).
const READ_WAITS_FOR_BUFFER: u32 = 1 << 2;
/// The bit of a read's word that is its link's wait for room ([`ReadFacts::waits_for_room`]).
const READ_WAITS_FOR_ROOM: u32 = 1 << 3;
/// The bit of a read's word that is its link's read stopped ([`ReadFacts::reads_stopped`]).
const READ_STOPPED: u32 = 1 << 4;
/// Where a read's word holds its link's Close: the session's word of it, in the byte here.
const READ_CLOSE_SHIFT: u32 = 8;
/// The byte of a read's word its link's Close is held in.
const READ_CLOSE_MASK: u64 = 0xff;

impl ReadFacts {
    /// What the read tells of `link`, the link it steps, read as the type its pump reads it as,
    /// whose session is `established` and staged the Close its word `close_word` names
    /// (`CloseReason::word_of`).
    pub fn of_link<L: ?Sized + SessionDatagramLink>(
        link: &L,
        established: bool,
        close_word: u64,
    ) -> Self {
        Self {
            established,
            holds_input: link.holds_input(),
            waits_for_buffer: waits_for_buffer(link),
            waits_for_room: false,
            reads_stopped: false,
            close_word,
        }
    }

    /// The Close the link's session staged, read off its word ([`Self::close_word`]).
    pub fn close_reason(&self) -> Option<CloseReason> {
        CloseReason::of_word(self.close_word)
    }

    /// The facts as a step of the link that took `took` (a unit of its input, or none) leaves
    /// them: a step that took nothing leaves no input to read at once, whatever the link says it
    /// holds, so the next read waits on the link instead of reading at once for nothing again, as
    /// zenoh-pico's read waits on its socket after a read that brought nothing
    /// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `return _z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT);`).
    #[must_use]
    pub fn after_step(mut self, took: bool) -> Self {
        self.holds_input &= took;
        self
    }

    /// The facts as one word, written at once.
    fn word(self) -> u32 {
        let mut word = 0;
        if self.established {
            word |= READ_ESTABLISHED;
        }
        if self.holds_input {
            word |= READ_HOLDS_INPUT;
        }
        if self.waits_for_buffer {
            word |= READ_WAITS_FOR_BUFFER;
        }
        if self.waits_for_room {
            word |= READ_WAITS_FOR_ROOM;
        }
        if self.reads_stopped {
            word |= READ_STOPPED;
        }
        // The session's words of its reasons fit the byte; one that did not would read as none.
        word |= u32::try_from(self.close_word & READ_CLOSE_MASK).unwrap_or(0) << READ_CLOSE_SHIFT;
        word
    }

    /// The facts `word` holds ([`Self::word`]).
    fn of_word(word: u32) -> Self {
        Self {
            established: word & READ_ESTABLISHED != 0,
            holds_input: word & READ_HOLDS_INPUT != 0,
            waits_for_buffer: word & READ_WAITS_FOR_BUFFER != 0,
            waits_for_room: word & READ_WAITS_FOR_ROOM != 0,
            reads_stopped: word & READ_STOPPED != 0,
            close_word: u64::from(word >> READ_CLOSE_SHIFT) & READ_CLOSE_MASK,
        }
    }
}

/// The words a link's node is kept in ([`SiteFacts::node`]).
const NODE_WORDS: usize = ZID_MAX / 4;

// A node's bytes fill its words whole.
const _: () = assert!(NODE_WORDS * 4 == ZID_MAX);

/// The count of a link's writes a writer read as it began ([`SiteFacts::write_mark`]): what it
/// tells the facts it drained up to when it leaves nothing owed ([`SiteFacts::wrote`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteMark(u32);

/// The facts of a face's link that a view of the face's place ([`SiteWire`]) reads with no lend
/// of the place, since a send may hold the place while it waits for its link's room. Each has its
/// own rule of who writes it, so no write is lost to another:
///
/// - the read's word ([`ReadFacts`]): written whole, after each step of the link's receive, by
///   the holder of the face's read alone, who also clears the facts as the place is given a link
///   or emptied of one ([`FaceSite::hold`], [`FaceSite::take`]);
/// - whether the link owes its stack a write: two counts, as a producer's and a consumer's. Whoever
///   leaves bytes owed on the link (a send under the place, or the read's step outside it) moves
///   `written` on, and whoever leaves nothing owed sets `drained` to the count of `written` it
///   read before it wrote ([`Self::write_mark`], [`Self::wrote`]). The link owes a write while
///   the two differ. A writer that finds the link's send half held by the other tells nothing,
///   that one telling as it lets go ([`Self::read_wrote`], [`FaceSite::tell_written`]);
/// - the node the link reached: told once per link by the read ([`Self::tell_node`]), and read
///   whole or not at all, as a sequence count guards its words across the change of the place's
///   link.
pub struct SiteFacts {
    /// The read's word ([`ReadFacts::word`]).
    read: AtomicU32,
    /// How many writes left bytes owed on the link.
    written: AtomicU32,
    /// The count of `written` the last writer that left nothing owed read as it began.
    drained: AtomicU32,
    /// Even while the node's words are whole, odd while the read writes them.
    node_seq: AtomicU32,
    /// The node's length, 0 for none.
    node_len: AtomicU32,
    /// The node's bytes, zero past its length.
    node_bytes: [AtomicU32; NODE_WORDS],
    /// Whether this node dialled the link, told with its node.
    #[cfg(feature = "listen")]
    dialled: crate::atomic::AtomicBool,
    /// Whether the link ran the multilink extension with its node, told as it is established.
    #[cfg(all(feature = "listen", feature = "transport-multilink"))]
    joins: crate::atomic::AtomicBool,
    /// Whether a teller is in (`Self::one_teller`): a debug build's check of the read's rule.
    #[cfg(debug_assertions)]
    telling: crate::atomic::AtomicBool,
}

impl SiteFacts {
    /// The facts of no link: not established, holding nothing, owing nothing, naming no node.
    fn new() -> Self {
        Self {
            read: AtomicU32::new(0),
            written: AtomicU32::new(0),
            drained: AtomicU32::new(0),
            node_seq: AtomicU32::new(0),
            node_len: AtomicU32::new(0),
            node_bytes: core::array::from_fn(|_| AtomicU32::new(0)),
            #[cfg(feature = "listen")]
            dialled: crate::atomic::AtomicBool::new(false),
            #[cfg(all(feature = "listen", feature = "transport-multilink"))]
            joins: crate::atomic::AtomicBool::new(false),
            #[cfg(debug_assertions)]
            telling: crate::atomic::AtomicBool::new(false),
        }
    }

    /// What the face's read last told of the link.
    #[inline]
    pub fn read(&self) -> ReadFacts {
        ReadFacts::of_word(self.read.load(Ordering::Acquire))
    }

    /// Tell `facts` of the link: by the holder of the face's read alone, after a step of the
    /// link's receive.
    #[inline]
    pub fn tell(&self, facts: ReadFacts) {
        let _one = self.one_teller();
        self.read.store(facts.word(), Ordering::Release);
    }

    /// The node the link reached, once the read told it; `None` before, and while the place's
    /// link is changed.
    pub fn node(&self) -> Option<SessionZid> {
        let seq = self.node_seq.load(Ordering::Acquire);
        if seq & 1 != 0 {
            return None;
        }
        let len = self.node_len.load(Ordering::Relaxed) as usize;
        let mut bytes = [0u8; ZID_MAX];
        for (word, chunk) in self.node_bytes.iter().zip(bytes.as_chunks_mut::<4>().0) {
            *chunk = word.load(Ordering::Relaxed).to_ne_bytes();
        }
        // Orders the reads of the words before the second read of the count: a word written by a
        // change begun after the first read is seen only with that change's count.
        fence(Ordering::Acquire);
        if self.node_seq.load(Ordering::Relaxed) != seq {
            return None;
        }
        SessionZid::new(bytes.get(..len)?).ok()
    }

    /// Whether the link's node, as the read told it, is `zid`: its words compared where they lie,
    /// read whole or not at all as [`Self::node`] reads them, and nothing copied. A node is stored
    /// zero-padded, so the padded words of `zid` compare as `same_zid` reads two zids. `false`
    /// before the node is told, while the place's link is changed, and for a `zid` longer than a
    /// zid.
    pub fn reaches(&self, zid: &[u8]) -> bool {
        let mut want = [0u8; ZID_MAX];
        let Some(into) = want.get_mut(..zid.len()) else {
            return false;
        };
        into.copy_from_slice(zid);
        let seq = self.node_seq.load(Ordering::Acquire);
        if seq & 1 != 0 || self.node_len.load(Ordering::Relaxed) == 0 {
            return false;
        }
        let same = self
            .node_bytes
            .iter()
            .zip(want.as_chunks::<4>().0)
            .all(|(word, four)| word.load(Ordering::Relaxed) == u32::from_ne_bytes(*four));
        // As in `Self::node`: the words read before the count is read again.
        fence(Ordering::Acquire);
        same && self.node_seq.load(Ordering::Relaxed) == seq
    }

    /// Whether the read told the link's node yet: read by the read itself, which tells it once.
    #[inline]
    pub fn has_node(&self) -> bool {
        self.node_len.load(Ordering::Relaxed) != 0
    }

    /// Tell the node the link reached, and whether this node `dialled` the link: by the holder
    /// of the face's read alone, once for each link the place is given. Where the session takes no
    /// link off a port, nothing reads which way its link went.
    pub fn tell_node(&self, node: &SessionZid, dialled: bool) {
        let _one = self.one_teller();
        debug_assert!(!self.has_node(), "a link's node is told once");
        #[cfg(feature = "listen")]
        self.dialled.store(dialled, Ordering::Relaxed);
        #[cfg(not(feature = "listen"))]
        let _ = dialled;
        self.write_node(node.as_slice());
    }

    /// Whether this node dialled the link, as told with its node; `false` before.
    #[cfg(feature = "listen")]
    pub fn dialled(&self) -> bool {
        self.dialled.load(Ordering::Relaxed)
    }

    /// Tell that the link ran the multilink extension with its node: by the holder of the face's
    /// read alone, before it tells the link established ([`Self::tell`]), whose word a reader
    /// reads first.
    #[cfg(all(feature = "listen", feature = "transport-multilink"))]
    pub fn tell_joins(&self) {
        let _one = self.one_teller();
        self.joins.store(true, Ordering::Relaxed);
    }

    /// Whether the link ran the multilink extension with its node, as told
    /// ([`Self::tell_joins`]); `false` before.
    #[cfg(all(feature = "listen", feature = "transport-multilink"))]
    pub fn joins(&self) -> bool {
        self.joins.load(Ordering::Relaxed)
    }

    /// The count of the link's writes as a writer begins ([`Self::wrote`]).
    #[inline]
    pub fn write_mark(&self) -> WriteMark {
        WriteMark(self.written.load(Ordering::Acquire))
    }

    /// What a write begun at `mark` left: the link owes its stack a write (`owes`), counted as
    /// one more write left owed, or it owes nothing, and every write counted up to `mark` was
    /// drained. A write counted after `mark` stays owed, whichever of the two writers is last.
    #[inline]
    pub fn wrote(&self, mark: WriteMark, owes: bool) {
        if owes {
            self.written.fetch_add(1, Ordering::Release);
        } else {
            debug_assert!(
                self.written.load(Ordering::Relaxed).wrapping_sub(mark.0) <= u32::MAX / 2,
                "a write's mark is a count its own site's writes reached"
            );
            self.drained.store(mark.0, Ordering::Release);
        }
    }

    /// What the read's step of `link`, begun at `mark`, left owed on it ([`Self::wrote`]), as the
    /// link answers with its send half free ([`SessionDatagramLink::owes_write_if_free`]). While a
    /// send holds that half nothing is told: the send holds the face's place and tells what it
    /// left as it lets go, draining to the mark it took as it began. A write counted here for it
    /// would come after that mark, and the face would look owing after the send wrote every byte:
    /// its read would then wait for room it has and step a link that brought nothing.
    #[inline]
    pub fn read_wrote<L: ?Sized + SessionDatagramLink>(&self, mark: WriteMark, link: &L) {
        if let Some(owes) = link.owes_write_if_free() {
            self.wrote(mark, owes);
        }
    }

    /// Whether the link owes its stack the rest of what it was handed: a write left owed that no
    /// writer drained since.
    #[inline]
    pub fn owes_write(&self) -> bool {
        self.drained.load(Ordering::Acquire) != self.written.load(Ordering::Acquire)
    }

    /// The facts of no link, as the place is given a link or emptied of one: by the holder of
    /// the face's read.
    // Out of line: each place given a link or emptied of one inlined the node's write.
    #[inline(never)]
    fn clear(&self) {
        let _one = self.one_teller();
        self.read.store(0, Ordering::Release);
        if self.has_node() {
            self.write_node(&[]);
        }
        #[cfg(feature = "listen")]
        self.dialled.store(false, Ordering::Relaxed);
        #[cfg(all(feature = "listen", feature = "transport-multilink"))]
        self.joins.store(false, Ordering::Relaxed);
        self.drained
            .store(self.written.load(Ordering::Acquire), Ordering::Release);
    }

    /// Write `node`'s bytes, none for no node, inside an odd count, so a reader reads them whole
    /// or reads none (`Self::node`).
    fn write_node(&self, node: &[u8]) {
        let mut bytes = [0u8; ZID_MAX];
        let len = node.len().min(ZID_MAX);
        if let (Some(into), Some(from)) = (bytes.get_mut(..len), node.get(..len)) {
            into.copy_from_slice(from);
        }
        let seq = self.node_seq.load(Ordering::Relaxed);
        self.node_seq.store(seq.wrapping_add(1), Ordering::Relaxed);
        // Orders the odd count before the words: a reader that sees a word of this write sees
        // the count moved, and reads none.
        fence(Ordering::Release);
        for (word, four) in self.node_bytes.iter().zip(bytes.as_chunks::<4>().0) {
            word.store(u32::from_ne_bytes(*four), Ordering::Relaxed);
        }
        self.node_len.store(len as u32, Ordering::Relaxed);
        self.node_seq.store(seq.wrapping_add(2), Ordering::Release);
    }

    /// The one teller of the read's facts: a debug build fails a second teller that comes in
    /// while one is in, which a teller other than the holder of the face's read would be.
    #[inline(always)]
    fn one_teller(&self) -> OneTeller<'_> {
        #[cfg(debug_assertions)]
        {
            let other = self.telling.swap(true, Ordering::Acquire);
            debug_assert!(
                !other,
                "a face's read facts are told by the holder of its read alone"
            );
            OneTeller {
                telling: &self.telling,
            }
        }
        #[cfg(not(debug_assertions))]
        {
            OneTeller {
                _of: core::marker::PhantomData,
            }
        }
    }
}

/// A teller of a site's read facts, in for as long as it lives (`SiteFacts::one_teller`).
struct OneTeller<'a> {
    #[cfg(debug_assertions)]
    telling: &'a crate::atomic::AtomicBool,
    #[cfg(not(debug_assertions))]
    _of: core::marker::PhantomData<&'a SiteFacts>,
}

#[cfg(debug_assertions)]
impl Drop for OneTeller<'_> {
    fn drop(&mut self) {
        self.telling.store(false, Ordering::Release);
    }
}

/// What the session's record of a face keeps of the link placed at the face's row while the link
/// is up or in its handshake ([`Link::Placed`]): a handle on that row, the waits on its input and
/// its room, read off the link once, as it is placed, and what it counts (`resource-snapshot`,
/// `link-loss-count`). The link's parts and its end lie in the row, apart from the session's
/// state, and are read through the handle ([`Self::wire`]); the waits are the session's own, so a
/// walk under the session's lock reads them with nothing of the row's read held.
// One handle on the row, not the row found by its place at each read: a read by place carries the
// rows' handle, the place and the row's lookup into every read of a link, which measured above
// the one load of a handle in every build (e2d 8.2).
pub struct PlacedLink<R: SiteRow> {
    row: core::ptr::NonNull<R>,
    input: Option<WaitOn>,
    room: Option<WaitOn>,
    /// What the link counts, kept with the record ([`Self::counted_by`]).
    #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
    count: Option<<R::Parts as WireParts>::Count>,
}

impl<R: SiteRow> PlacedLink<R> {
    /// The link placed from `row`, waited on by `input` for its input and by `room` for its
    /// room.
    ///
    /// # Safety
    ///
    /// `row` lives, at the address it has now, for as long as the link placed is read through
    /// this record ([`Self::wire`]): the record may outlive the row only once nothing reads its
    /// link again. What a read asks of the link inside a lend of the row's place finds the place
    /// held, on every kind, and is owed or not done.
    pub unsafe fn new(row: &R, input: Option<WaitOn>, room: Option<WaitOn>) -> Self {
        Self {
            row: core::ptr::NonNull::from(row),
            input,
            room,
            #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
            count: None,
        }
    }

    /// What a wait for room on the link waits on, as the link gave it when it was placed.
    pub fn room_wait(&self) -> Option<WaitOn> {
        self.room
    }

    /// The link, reading what it counted through `count`, which the record keeps until the link
    /// goes: the session retires a link it lets go of by this reading (`resource-snapshot`), which
    /// a place held by another holder, or emptied before the record lets go, would read as
    /// nothing, and a program asks the frames the link lost (`link-loss-count`) while another
    /// thread steps it. A link placed with no count reads nothing counted.
    #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
    #[must_use]
    pub fn counted_by(mut self, count: <R::Parts as WireParts>::Count) -> Self {
        self.count = Some(count);
        self
    }

    /// The row the link was placed from.
    #[inline(always)]
    fn row(&self) -> &R {
        // SAFETY: the row lives while the link is read (`Self::new`), and only a read of it
        // reaches the row.
        unsafe { self.row.as_ref() }
    }

    /// `on` on the wire of the parts when the row's place lends them now, by a try of the place
    /// that waits for nothing, telling the place's facts what the lend left owed on the link
    /// ([`FaceSite::tell_written`]). What the lend came to; `on` ran only where it is
    /// [`Lend::Lent`]. Out of line, and handed `on` by reference, so every act of a view and
    /// every lend of the link's session it makes, whatever its answer, goes through one body of
    /// the try and its pay; on the record, which its callers hold, not on a view of it.
    #[inline(never)]
    fn lend_wire(&self, on: &mut (dyn OnWire<<R::Parts as WireParts>::Wire> + Send)) -> Lend<()> {
        let site = self.row().site();
        let lent = site.try_lend(|held| {
            let mark = site.facts().write_mark();
            let lent = held.lend(|parts| {
                let wire = parts.wire()?;
                on.on(wire);
                Some(())
            });
            site.tell_written(mark, held);
            lent
        });
        match lent {
            Lend::Lent(Some(())) => Lend::Lent(()),
            Lend::Lent(None) | Lend::Empty => Lend::Empty,
            Lend::Held => Lend::Held,
        }
    }
}

impl<R: SiteRow> LinkCounts for PlacedLink<R> {
    /// Read through the count the record keeps ([`Self::counted_by`]), with no lend of the place.
    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> BuildMessageReading {
        self.count
            .as_ref()
            .map_or_else(BuildMessageReading::empty, MessageCount::reading)
    }

    /// Read through the count the record keeps, with no lend of the place; `None` for a link
    /// placed with none.
    #[cfg(feature = "link-loss-count")]
    fn link_loss(&self) -> Option<LinkLoss> {
        self.count.as_ref().map(MessageCount::loss)
    }
}

impl<R: SiteRow> PlacedWire for PlacedLink<R> {
    type Wire<'w>
        = SiteWire<'w, R>
    where
        R: 'w;

    /// The link as a read sees it: a view of the place of the row it was placed from, its session
    /// ended through the row's end.
    #[inline(always)]
    fn wire(&self) -> SiteWire<'_, R> {
        SiteWire { placed: self }
    }
}

/// A face's link whose parts lie in a face's place ([`FaceSite`]), apart from the session's
/// state, read where the session's record of the face says a link is placed: a view of what the
/// record keeps of the link ([`PlacedLink`]), the place and the end of the row it was placed from
/// reached through it, made for each read and holding nothing of its own ([`PlacedWire`]).
///
/// The supervisor reads it under the session's lock, which never waits on a face, and a send may
/// hold the place while it waits for its link's room, so each fact of the link is read off the
/// place's facts ([`SiteFacts`]), which the face's read tells, with no lend of the place: a place
/// that holds no wire reads as a link that holds no input, owes no write, is not established and
/// names no node and no Close. What the view asks of the link (a close, a write of what it owes)
/// tries the place and waits for nothing; a close it cannot tell then is owed to the place's
/// holder, which tells it before letting go. How its session ends is read and asked through its row's
/// end ([`SiteRow::end`]), with no lend of the place.
// One handle, the record's keep, which holds the row's: a view is one register.
pub struct SiteWire<'a, R: SiteRow> {
    placed: &'a PlacedLink<R>,
}

/// A face's row as a view of its link reads it ([`SiteWire`]): the place the link's parts lie in
/// and the end its session is ended by, both found from the one row.
pub trait SiteRow {
    /// How the place is held.
    type Kind: LockKind;
    /// The parts of the link the place holds.
    type Parts: WireParts;
    /// What the link's session is ended by.
    type End: LinkEnd;

    /// The place the link's parts lie in.
    fn site(&self) -> &FaceSite<Self::Kind, Self::Parts>;

    /// The end the link's session is ended by: where each face's end lies in its face, what names
    /// the face whose place the view reaches.
    fn end(&self) -> Self::End;
}

impl<'a, R: SiteRow> SiteWire<'a, R> {
    /// The row the link was placed from.
    #[inline(always)]
    fn row(&self) -> &'a R {
        self.placed.row()
    }

    /// The end the link's session is ended by: where each face's end lies in its face, what
    /// names the face whose place the view reaches.
    pub fn end(&self) -> R::End {
        self.row().end()
    }

    /// What the face's read last told of the link ([`SiteFacts::read`]).
    #[inline(always)]
    fn facts(&self) -> ReadFacts {
        self.row().site().facts().read()
    }

    /// `f` on the wire of the parts when the place lends them now, through the one body of the
    /// lend (`Self::lend_wire`); nothing while another holder has the place.
    #[inline(always)]
    fn act(&self, f: impl Fn(&<R::Parts as WireParts>::Wire) + Send) {
        let _ = self.lend_wire(&mut ActOn(f));
    }

    /// [`PlacedLink::lend_wire`], through the record the view reads.
    #[inline(always)]
    fn lend_wire(&self, on: &mut (dyn OnWire<<R::Parts as WireParts>::Wire> + Send)) -> Lend<()> {
        self.placed.lend_wire(on)
    }
}

/// What a view runs on the wire of the parts as the place lends them (`PlacedLink::lend_wire`).
/// A trait of one method, so the one body of the lend reaches it through a vtable that carries
/// no `call_once` shim beside it, as a closure's would.
trait OnWire<W> {
    /// Run on `wire`.
    fn on(&mut self, wire: &W);
}

/// An act on the wire (`SiteWire::act`).
struct ActOn<F>(F);

/// A turn of the close of the wire at `now_us`, and where it left the close
/// (`SiteWire`'s `FaceWire::close_turn`).
struct TurnOn {
    now_us: u64,
    turn: CloseTurn,
}

impl<W: FaceWire> OnWire<W> for TurnOn {
    fn on(&mut self, wire: &W) {
        self.turn = wire.close_turn(self.now_us);
    }
}

impl<W, F: Fn(&W)> OnWire<W> for ActOn<F> {
    fn on(&mut self, wire: &W) {
        (self.0)(wire);
    }
}

/// A lend of the session of the wire to `f`, run once, and what it came to (`SiteWire`'s
/// `LendsSession::try_session`).
struct LendInto<F, U> {
    f: Option<F>,
    answer: Option<Lend<U>>,
}

impl<W, U, F> OnWire<W> for LendInto<F, U>
where
    W: LendsSession,
    U: Send,
    F: FnOnce(&W::Session) -> U + Send,
{
    fn on(&mut self, wire: &W) {
        if let Some(f) = self.f.take() {
            self.answer = Some(wire.try_session(f));
        }
    }
}

impl<R: SiteRow> FaceSession for SiteWire<'_, R> {
    fn established(&self) -> bool {
        self.facts().established
    }

    fn node(&self) -> Option<SessionZid> {
        self.row().site().facts().node()
    }

    fn reaches(&self, zid: &[u8]) -> bool {
        self.row().site().facts().reaches(zid)
    }

    #[cfg(feature = "listen")]
    fn dialled(&self) -> bool {
        self.row().site().facts().dialled()
    }

    #[cfg(all(feature = "listen", feature = "transport-multilink"))]
    fn joins(&self) -> bool {
        self.row().site().facts().joins()
    }

    /// Told as a close ([`FaceWire::close`]): the end of an established link, left to the
    /// place's holder when another thread holds it.
    fn end(&self) {
        self.row().site().close_or_next();
    }

    /// Told through a lend of the place: a link another thread holds now is told nothing here,
    /// and its close is left to that holder whole (`FaceWire::close`).
    fn tell_end(&self) {
        self.act(|wire| wire.tell_end());
    }

    fn close_reason(&self) -> Option<CloseReason> {
        self.facts().close_reason()
    }

    // What a wait found is not told: a link whose parts lie in a place is stepped by the face's
    // read where it lies, which reads its input at every step, so the provided form, which keeps
    // nothing, is the view's, and a wait lends nothing of the place.

    /// Read through the count the record keeps ([`PlacedLink::counted_by`]).
    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> BuildMessageReading {
        self.placed.message_reading()
    }

    /// Read through the count the record keeps; `None` for a link placed with none.
    #[cfg(feature = "link-loss-count")]
    fn link_loss(&self) -> Option<LinkLoss> {
        self.placed.link_loss()
    }
}

impl<R: SiteRow> FaceWire for SiteWire<'_, R> {
    fn finished(&self) -> bool {
        self.row().end().finished()
    }

    fn abort(&self) {
        self.row().end().abort();
    }

    fn holds_input(&self) -> bool {
        self.facts().holds_input
    }

    fn owes_write(&self) -> bool {
        self.row().site().facts().owes_write()
    }

    fn waits_for_buffer(&self) -> bool {
        self.facts().waits_for_buffer
    }

    fn waits_for_room(&self) -> bool {
        self.facts().waits_for_room
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.placed.input
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.placed.room
    }

    /// The establishment is read by the holder that tells the close, so a link another thread
    /// holds now is closed once it lets go, as far as it is established then.
    fn close(&self) {
        self.row().site().close_or_next();
    }

    fn write_owed_now(&self) {
        self.act(|wire| wire.write_owed_now());
    }

    /// The establishment is read by the holder that tells it, as a close reads it.
    fn tell_close(&self) {
        self.act(|wire| wire.tell_close());
    }

    /// Taken through a lend of the place, which waits for nothing: a link another thread holds
    /// now is [`CloseTurn::Held`], for a later turn to reach, or for its holder to close whole
    /// as it lets go. A place that holds no link has nothing to drain.
    fn close_turn(&self, now_us: u64) -> CloseTurn {
        let mut turn = TurnOn {
            now_us,
            turn: CloseTurn::Ended,
        };
        match self.lend_wire(&mut turn) {
            Lend::Held => CloseTurn::Held,
            Lend::Lent(()) | Lend::Empty => turn.turn,
        }
    }

    // Read through a lend of the place: a link another thread holds now is that holder's to step,
    // and bounds no wait of this one's.
    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    fn step_due_ms(&self) -> Option<u64> {
        let due = crate::atomic::AtomicU64::new(u64::MAX);
        self.act(|wire| {
            if let Some(ms) = wire.step_due_ms() {
                due.store(ms, crate::atomic::Ordering::Relaxed);
            }
        });
        Some(due.into_inner()).filter(|&ms| ms != u64::MAX)
    }

    /// The three facts in one read of the word the face's read told, and of the place's counts
    /// of its writes; a place that holds no wire looks quiet.
    fn look(&self) -> WireLook {
        let facts = self.facts();
        if facts.holds_input {
            WireLook::HoldsInput
        } else if facts.waits_for_buffer {
            WireLook::WaitsForBuffer
        } else if facts.reads_stopped {
            WireLook::StoppedForRoom
        } else if facts.waits_for_room {
            WireLook::WaitsForRoom
        } else if self.owes_write() {
            WireLook::OwesWrite
        } else {
            WireLook::Quiet
        }
    }
}

/// A send reaches the session by a try of the place, which waits for nothing: inside a lend of
/// the place on the calling thread, the holder's own, it finds the place held.
impl<R: SiteRow> LendsSession for SiteWire<'_, R>
where
    <R::Parts as WireParts>::Wire: LendsSession,
{
    type Session = <<R::Parts as WireParts>::Wire as LendsSession>::Session;

    fn try_session<U: Send>(&self, f: impl FnOnce(&Self::Session) -> U + Send) -> Lend<U> {
        let mut lend = LendInto {
            f: Some(f),
            answer: None,
        };
        match (self.lend_wire(&mut lend), lend.answer) {
            (Lend::Lent(()), Some(answer)) => answer,
            (Lend::Held, _) => Lend::Held,
            _ => Lend::Empty,
        }
    }
}

/// What a face holds for its link: nothing, a dial under way, or the link a dial made or a port
/// gave. Where the link stands (dialled, in its handshake, up, waiting, standing by) is the face's
/// life's alone ([`FaceRecord::life`]); this is the I/O that life asks for. A dial under way lies
/// apart from the face, in the row of the dials its place of the faces' table holds ([`DialRow`]):
/// a face has one dial at most, and its link is no larger than a handle on a link's place
/// whatever it holds.
pub enum Link<W, D> {
    /// No link: not dialled yet, between two dials, waiting to dial again, or standing by.
    Idle,
    /// A dial under way, in its place's row, asked at each move of the face ([`Dial::answer`]).
    Dialing(DialRow<D>),
    /// A link in its handshake or established, as the record keeps it: the session's sends go
    /// through it once it is up.
    Placed(W),
}

impl<W, D> Link<W, D> {
    /// What the record keeps of the link while it is in its handshake or up.
    pub fn placed(&self) -> Option<&W> {
        match self {
            Link::Placed(placed) => Some(placed),
            _ => None,
        }
    }

    /// The wire of the link while it is in its handshake or up ([`PlacedWire`]).
    pub fn wire(&self) -> Option<W::Wire<'_>>
    where
        W: PlacedWire,
    {
        self.placed().map(PlacedWire::wire)
    }

    /// No link in place of a dial: whether the link was one. The dial lies in its place's row
    /// and is let go of there (`Dial::let_go_in`), so the link lets go of nothing; any other
    /// link is left as it is.
    fn end_dialing(&mut self) -> bool {
        let Link::Dialing(_) = self else {
            return false;
        };
        *self = Link::Idle;
        true
    }
}

/// That a face's dial under way lies in the row of the dials its place of the faces' table holds
/// ([`Link::Dialing`], `TablePlace::face_and_row_mut`). Only the supervisor makes one, as it
/// writes a dial into the row ([`LinkSupervisor::put_dial`]), so a link that is a dial has one in
/// its row; the dial's type is the row's.
// A dial (its endpoint's text and the addresses its host resolved to) is far larger than a handle
// on a link's place. Held in the place beside the face and not in its link, it takes the room it
// took there, in the memory the table reserved, and the link is as large as a handle.
pub struct DialRow<D>(core::marker::PhantomData<fn() -> D>);

/// The row of the dials at one place of the faces' table (`TablePlace::face_and_row`): the
/// dial under way of the face at that place, or none.
pub type DialPlace<D> = Option<Dial<D>>;

/// The texts of the endpoints a session dials and listens on, each written once when the session
/// opens into a row of the memory it reserved then (`docs/c-abi-architecture.md`, P1 and P3):
/// a dial or a port names its endpoint by its row, and nothing copies the text after the open.
/// The dial rows are at most the build's `MAX_STATIC_CONNECT`, and the listen rows at most its
/// `MAX_ADMIN_LOCATORS`, the listening locators a node holds, which the session's plan holds each
/// count to before it lends the rows; each row at most `MAX_LOCATOR_LEN` bytes. The rows are of
/// the storage `P` of the session's own state: the rows its open lent ([`Lent`]), or, where the
/// session's tables take their memory on use ([`OnUse`]), rows of the allocator counted to the
/// endpoints the session names, taken at the first text of each role written.
pub struct EndpointTexts<P: Storage = Lent> {
    dial: EndpointRows<P>,
    listen: EndpointRows<P>,
}

/// The rows of one role's endpoint texts ([`EndpointTexts`]). The two roles' tables are one type,
/// bounded by the larger of their two limits, so one body writes and reads either.
pub type EndpointRows<P = Lent> = BoundedVec<
    LocatorText,
    {
        let dials = caps::MAX_STATIC_CONNECT;
        let listens = caps::MAX_ADMIN_LOCATORS;
        if dials > listens {
            dials
        } else {
            listens
        }
    },
    P,
>;

/// The most rows of either role's endpoint texts a build lends, the rows of [`EndpointRows`]: the
/// larger of `MAX_STATIC_CONNECT` and `MAX_ADMIN_LOCATORS`.
pub const ENDPOINT_TEXT_ROWS: usize = <EndpointRows>::ROWS;

/// Which of a session's endpoints a text is: one it dials, or one it listens on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointRole {
    /// An endpoint the session dials.
    Dial,
    /// An endpoint the session listens on.
    Listen,
}

impl EndpointRole {
    /// The endpoint in row `row` of the config's endpoints of this role.
    pub const fn at(self, row: usize) -> EndpointAt {
        match self {
            EndpointRole::Dial => EndpointAt::Dial(row),
            EndpointRole::Listen => EndpointAt::Listen(row),
        }
    }
}

/// Why an endpoint's text has no row ([`EndpointTexts::write`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointTextRefused {
    /// The text is longer than a row, `MAX_LOCATOR_LEN` bytes; `len` is its length.
    TooLong {
        /// The text's length in bytes.
        len: usize,
    },
    /// Every row the session reserved for its endpoints holds one already.
    Full,
    /// The rows are taken of the allocator at the first text of their role, and it had no room
    /// for them; `bytes` is what they take.
    NoMemory {
        /// The bytes of the role's rows.
        bytes: usize,
    },
}

impl EndpointTexts<OnUse> {
    /// The texts of a session that names `dials` endpoints to dial and `listens` to listen on,
    /// each role's table held to the build's bound and taking no memory before its first text.
    pub const fn counted(dials: usize, listens: usize) -> Self {
        Self {
            dial: EndpointRows::<OnUse>::counted(dials),
            listen: EndpointRows::<OnUse>::counted(listens),
        }
    }
}

impl<P: Storage> EndpointTexts<P> {
    /// The texts of a session whose open lent `dial` for its endpoints to dial and `listen` for
    /// those to listen on, none written yet.
    pub fn over(dial: EndpointRows<P>, listen: EndpointRows<P>) -> Self {
        Self { dial, listen }
    }

    /// Write the text of the next endpoint of `role`, in the order the session dials them or
    /// listens on them: its place, which a dial names it by ([`DialEndpoint::Listed`]) or a port
    /// by (`DialEndpoint::Port`, with `listen`).
    #[inline(never)]
    pub fn write(&mut self, role: EndpointRole, text: &str) -> Result<usize, EndpointTextRefused>
    where
        P: wz_session_core::bounded::SeqsGrow,
    {
        let rows = match role {
            EndpointRole::Dial => &mut self.dial,
            EndpointRole::Listen => &mut self.listen,
        };
        // One copy, all or nothing, and not heapless's append of a byte at a time.
        let mut row = LocatorText::new();
        push_text(&mut row, text).map_err(|_| EndpointTextRefused::TooLong { len: text.len() })?;
        let at = rows.len();
        let free = rows.free_slots();
        if free == 0 {
            return Err(EndpointTextRefused::Full);
        }
        // A free row the push does not take is one whose memory the allocator refused, which
        // only a table that takes its rows at its first value asks it for.
        let bytes = at
            .saturating_add(free)
            .saturating_mul(core::mem::size_of::<LocatorText>());
        rows.push(row)
            .map_err(|_| EndpointTextRefused::NoMemory { bytes })?;
        Ok(at)
    }

    /// [`Self::write`] of an endpoint to dial.
    #[inline]
    pub fn write_dial(&mut self, text: &str) -> Result<usize, EndpointTextRefused>
    where
        P: wz_session_core::bounded::SeqsGrow,
    {
        self.write(EndpointRole::Dial, text)
    }

    /// [`Self::write`] of an endpoint to listen on.
    #[inline]
    pub fn write_listen(&mut self, text: &str) -> Result<usize, EndpointTextRefused>
    where
        P: wz_session_core::bounded::SeqsGrow,
    {
        self.write(EndpointRole::Listen, text)
    }

    /// Let go of every endpoint to dial, so the next written takes the first row again: what a
    /// session whose endpoints to dial a lookup writes asks before each lookup writes them. The
    /// rows are kept, so writing them again takes no memory.
    pub fn clear_dials(&mut self) {
        self.dial.clear();
    }

    /// The text of the endpoint of `role` at `at`; empty past the last.
    #[inline(never)]
    pub fn text(&self, role: EndpointRole, at: usize) -> &str {
        let rows = match role {
            EndpointRole::Dial => &self.dial,
            EndpointRole::Listen => &self.listen,
        };
        rows.get(at).map_or("", LocatorText::as_str)
    }

    /// The text of the endpoint to dial at `at`; empty past the last.
    #[inline]
    pub fn dial_text(&self, at: usize) -> &str {
        self.text(EndpointRole::Dial, at)
    }

    /// The text of the endpoint to listen on at `at`; empty past the last.
    #[inline]
    pub fn listen_text(&self, at: usize) -> &str {
        self.text(EndpointRole::Listen, at)
    }

    /// How many endpoints the session dials.
    pub fn dials(&self) -> usize {
        self.dial.len()
    }

    /// How many endpoints the session listens on.
    pub fn listens(&self) -> usize {
        self.listen.len()
    }
}

/// Which endpoint a dial reaches: one of the session's own to dial, by its row; one of those it
/// listens on, by its row, for a link taken off that port; or one named by whoever asked for the
/// dial after the open, its text held by the dial alone. None allocates. A build without
/// `listen` takes no port and dials no face beside the dial role's, so its endpoint is a row
/// alone: every dial, link and refusal that carries one moves a word, not a text.
// A path's text is held in place up to MAX_LOCATOR_LEN, with a heap or without one, so the
// variants that name a path are as large as the bound; a value of this type is a step's, on the
// stack, never a table's row, and boxing the large ones would take the heap a fixed build has not.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialEndpoint {
    /// The endpoint to dial in this row of the session's texts.
    Listed(usize),
    /// The endpoint to listen on in this row of the session's texts.
    #[cfg(feature = "listen")]
    Port(usize),
    /// An endpoint named apart from the session's texts, and the node the dial is made for where
    /// it names one ([`DialNamed::for_node`]).
    #[cfg(feature = "listen")]
    Named(LocatorText, Option<NodeZid>),
}

/// The zid of the node a dial is made for, in its sixteen-byte form.
pub type NodeZid = [u8; wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES];

impl DialEndpoint {
    /// The endpoint a dial reaches: the one `named` names apart from the session's, or else the
    /// session's own to dial in `row`, the row its face's life dials
    /// (`UnicastLink::endpoint_row`).
    pub fn of(row: usize, named: DialNamed) -> Self {
        #[cfg(feature = "listen")]
        if let Some(text) = named.text {
            return DialEndpoint::Named(text, named.node);
        }
        #[cfg(not(feature = "listen"))]
        let DialNamed {} = named;
        DialEndpoint::Listed(row)
    }

    /// What a dial holds of the endpoint beside its face's life's row ([`DialNamed`]): the text
    /// of one named apart, nothing for the session's own.
    pub fn into_named(self) -> DialNamed {
        #[cfg(feature = "listen")]
        if let DialEndpoint::Named(text, node) = self {
            return DialNamed {
                text: Some(text),
                node,
            };
        }
        #[cfg(not(feature = "listen"))]
        let DialEndpoint::Listed(_) = self;
        DialNamed::default()
    }

    /// The endpoint's text, read in `texts`, the session's; a row past the last reads empty.
    pub fn text<'a, P: Storage>(&'a self, texts: &'a EndpointTexts<P>) -> &'a str {
        match self {
            DialEndpoint::Listed(at) => texts.dial_text(*at),
            #[cfg(feature = "listen")]
            DialEndpoint::Port(at) => texts.listen_text(*at),
            #[cfg(feature = "listen")]
            DialEndpoint::Named(text, _) => text,
        }
    }

    /// The node the dial is made for, whose zid its link's InitAck must carry: one named apart
    /// for a node ([`DialNamed::for_node`]); `None` for any other.
    #[cfg(feature = "listen")]
    pub fn node(&self) -> Option<NodeZid> {
        match self {
            DialEndpoint::Named(_, node) => *node,
            _ => None,
        }
    }
}

/// What a dial holds of the endpoint it reaches that its face's life does not name. One of the
/// session's own endpoints is named by the life's row alone (`UnicastLink::endpoint_row`), so
/// the dial keeps no copy of it; with `listen`, an endpoint named apart from the session's by
/// whoever asked for the dial after the open is held here, its text. A build without `listen`
/// dials the session's own endpoints alone, and this holds nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DialNamed {
    #[cfg(feature = "listen")]
    text: Option<LocatorText>,
    #[cfg(feature = "listen")]
    node: Option<NodeZid>,
}

impl DialNamed {
    /// An endpoint named apart from the session's, by its text.
    #[cfg(feature = "listen")]
    pub fn apart(text: LocatorText) -> Self {
        Self {
            text: Some(text),
            node: None,
        }
    }

    /// An endpoint named apart from the session's, by its text, dialled for the node of zid
    /// `node`: a link whose InitAck carries another zid closes before its Open, as upstream's dial
    /// of a node it scouted does (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `match manager.open_transport_unicast_with_zid(endpoint, zid).await {`).
    #[cfg(feature = "listen")]
    pub fn for_node(text: LocatorText, node: NodeZid) -> Self {
        Self {
            text: Some(text),
            node: Some(node),
        }
    }
}

/// A face's dial under way: what it holds of the endpoint it dials beside its face's life's row
/// ([`DialNamed`]), the network's answer still to come, the stack's own dial `D` held by value,
/// and, with `dial-in-flight`, the addresses of a named host it passes to when that one is
/// refused once under way ([`crate::dial::HostWalk`]).
pub struct Dial<D> {
    named: DialNamed,
    pending: D,
    #[cfg(feature = "dial-in-flight")]
    walk: HostWalk,
}

impl<D> Dial<D> {
    /// The dial `pending` of one of the session's endpoints, with no address to pass to.
    pub fn new(pending: D) -> Self {
        Self::begun(Begun::alone(pending))
    }

    /// The dial `begun` of one of the session's endpoints, with the addresses it passes to.
    pub fn begun(begun: Begun<D>) -> Self {
        Self::named(DialNamed::default(), begun)
    }

    /// The dial `begun` of the endpoint `named` names, with the addresses it passes to.
    pub fn named(named: DialNamed, begun: Begun<D>) -> Self {
        Self {
            named,
            pending: begun.pending,
            #[cfg(feature = "dial-in-flight")]
            walk: begun.walk,
        }
    }

    /// The endpoint dialled, the session's own in `row` unless the dial names one apart, moved
    /// out of a dial that is over and is let go of next. Only what the dial names is moved out,
    /// and the dial is let go of where it lies: a dial moved out whole would be copied to the
    /// caller's frame.
    #[inline]
    fn take_endpoint(&mut self, row: usize) -> DialEndpoint {
        DialEndpoint::of(row, core::mem::take(&mut self.named))
    }

    /// Let go of the dial in `dials`, its face's row of the dials, which is over: the endpoint it
    /// dialled, the session's own in `row` unless it names one apart; `None` for a row that
    /// holds no dial.
    #[inline]
    fn end_in(dials: &mut Option<Self>, row: usize) -> Option<DialEndpoint> {
        let endpoint = dials.as_mut()?.take_endpoint(row);
        Self::let_go_in(dials);
        Some(endpoint)
    }

    /// Let go of the dial `row` holds, where it lies, the row empty after.
    // Out of line: every place a dial is let go of (its end, a link put over it, the session's
    // end, its face's place freed) keeps a call here, and the dial's drop is this body alone.
    #[inline(never)]
    fn let_go_in(row: &mut Option<Self>) {
        *row = None;
    }

    /// Ask the dial whether its link is made: the link, the refusal, or `None` while it is still
    /// being made. What a session's driver reads of a dial at each move of its face
    /// ([`LinkSupervisor::read_face`]).
    pub fn answer<P, N: CountKind>(&mut self) -> Option<Result<OpenedLink<P, N>, LinkOpenError>>
    where
        P: SharedPump<N>,
        D: PendingDial<P, N>,
    {
        self.pending.poll()
    }

    /// [`Self::answer`], where, with `dial-in-flight`, a refusal passes the dial to the next
    /// address of its host on `links` while one is left: the dial is then under way again, `None`
    /// is answered, and the next address is asked at the next step, as a dial just begun is. The
    /// refusal of the last address tried is the dial's. Without it the dial keeps no address to
    /// pass to, and its refusal is the dial's: the IP stack's dial is answered in the call that
    /// begins it, whose walk met every refusal already. A link made is answered as it comes. Out
    /// of line: a face's read, a dial asked once as it begins and a face's dial asked by its own
    /// slot ([`LinkSupervisor::answer_face_dial`]) share it. The next address is begun as an
    /// address of the endpoint the dial reaches, as the first was (`crate::dial::begin`): the one
    /// it names apart, or the session's own to dial in `row` of `texts` ([`Self::endpoint_text`]).
    #[inline(never)]
    pub fn answer_on<N: CountKind, L, Q: Storage>(
        &mut self,
        links: &L,
        row: usize,
        texts: &EndpointTexts<Q>,
    ) -> DialAnswer<L::Pump, N>
    where
        L: SessionLinks<N, Dial = D>,
        D: PendingDial<L::Pump, N>,
    {
        let answer = self.pending.poll();
        #[cfg(feature = "dial-in-flight")]
        if let Some(Err(refused)) = answer {
            let peer = dial_peer(&self.named, row, texts);
            return match self
                .walk
                .pass_on::<N, L>(links, &self.pending, refused, peer)
            {
                // The refused dial has handed out all it held, so it is let go of as the next is
                // put in its place.
                Ok(next) => {
                    self.pending = next;
                    None
                }
                Err(last) => Some(Err(last)),
            };
        }
        #[cfg(not(feature = "dial-in-flight"))]
        let _ = (links, row, texts);
        answer
    }

    /// The text of the endpoint the dial reaches: the one it names apart from the session's, or
    /// the session's own to dial in `row`, the row its face's life dials, read in `texts`.
    pub fn endpoint_text<'a, Q: Storage>(
        &'a self,
        row: usize,
        texts: &'a EndpointTexts<Q>,
    ) -> &'a str {
        endpoint_text(&self.named, row, texts)
    }
}

/// The text of the endpoint a dial that holds `named` reaches ([`Dial::endpoint_text`]), read
/// from the dial's field alone, so the dial's other fields can be lent beside it.
fn endpoint_text<'a, Q: Storage>(
    named: &'a DialNamed,
    row: usize,
    texts: &'a EndpointTexts<Q>,
) -> &'a str {
    #[cfg(feature = "listen")]
    if let Some(text) = &named.text {
        return text;
    }
    #[cfg(not(feature = "listen"))]
    let DialNamed {} = named;
    texts.dial_text(row)
}

/// The endpoint a dial that holds `named` reaches, as each address of it is begun: the one it
/// names apart, which no row of the session's holds, or the session's own in `row`, read in
/// `texts`.
#[cfg(feature = "dial-in-flight")]
fn dial_peer<'a, Q: Storage>(
    named: &'a DialNamed,
    row: usize,
    texts: &'a EndpointTexts<Q>,
) -> DialPeer<'a> {
    #[cfg(feature = "listen")]
    if let Some(text) = &named.text {
        return DialPeer::of(text);
    }
    #[cfg(not(feature = "listen"))]
    let DialNamed {} = named;
    DialPeer::in_row(texts.dial_text(row), row)
}

/// The answer of a face's dial under way: the link it made, the refusal, or `None` while it is
/// still being made.
pub type DialAnswer<P, N = OneTask> = Option<Result<OpenedLink<P, N>, LinkOpenError>>;

/// What a face's dial asked where it lies in the face answered
/// ([`LinkSupervisor::answer_face_dial`]): the link it made or the refusal, with the endpoint it
/// dialled.
pub type FaceDialAnswer<P, N = OneTask> = (Result<OpenedLink<P, N>, LinkOpenError>, DialEndpoint);

/// Which links to a node [`LinkSupervisor`]'s scan of the faces answers.
#[cfg(feature = "listen")]
#[derive(Clone, Copy)]
enum NodeLinks {
    /// Every link to the node, up or in its handshake, whichever way it went.
    Any,
    /// A link to the node whose handshake completed, whichever way it went.
    Reached,
    /// The link a new one to the node is judged against (`LinkSupervisor::read_node`).
    Rival {
        /// Whether the new link ran the multilink extension with the node: a link that ran it
        /// too is no rival of it.
        #[cfg(feature = "transport-multilink")]
        joins: bool,
    },
}

/// What a session reads of a face at a step ([`LinkSupervisor::read_face`]): its role, where its
/// link stands, and what it did since. The answer of its dial, kept for the link it made, is
/// written where the reader asked for it, so a step that reads an established face moves no
/// room for a link it does not have.
pub struct FaceRead {
    /// Which face it is: the dial role's, or one taken besides.
    pub role: LinkRole,
    /// What the face's link came to since it was last read, as its life's input.
    pub input: LinkInput,
}

/// Why the handshake of a face ended ([`LinkSupervisor::handshake_end`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeEnd {
    /// This end closed the link, with this reason. A Close its peer sent names none here: it
    /// ends the link's task ([`Self::Ended`]).
    Closed(CloseReason),
    /// The link's task ended, this end having staged no Close: a link lost, or one its peer
    /// closed.
    Ended,
    /// The handshake was still under way when it was given up.
    NoAnswerInTime,
}

/// A port the session listens on, its row in the session's list of ports to listen on, and the row
/// of the endpoint its links are stated for, when the session states one. A build without
/// `listen` opens no port, so it holds none of them.
#[cfg(feature = "listen")]
struct Listening<T> {
    listener: T,
    /// Its row in the list the session was opened with, which a port that breaks leaves to it: a
    /// link it takes is named by that row and not by its place among the ports open now.
    row: usize,
    endpoint: Option<usize>,
    /// What the port gave the last read's wait to wait on, when the port is asked for a
    /// connection only once a wait found it ready (`LinkListener::asked_when_ready`); `None` for
    /// a port asked at every step.
    on: Option<WaitOn>,
    /// Whether a wait found the port ready since it last had no connection to give.
    ready: bool,
    /// Whether the port gives no wait now and is asked only once its own work wakes the session
    /// (`LinkListener::wake_on_progress`): it answered that it is asked when ready with nothing to
    /// wait on, as a line a link holds does, and the session gave it its wake, which ends the
    /// read's wait. Only a build with a port that wakes the session holds it.
    #[cfg(any(feature = "quic", feature = "serial"))]
    asleep: bool,
    /// Where the port stands: as its stack answered when it was kept, and from the step its stack
    /// first answered, for a port whose open was under way then (`LinkListener::opening`).
    state: PortState,
    /// The pace the port is listened on again at, from its first refusal after the session
    /// listened on it until it listens ([`LinkSupervisor::listen_again_at`]).
    pace: Option<RetryPace>,
}

#[cfg(feature = "listen")]
impl<T> Listening<T> {
    /// Whether the port sleeps until its own work wakes the session (`Listening::asleep`): never
    /// in a build with no port that wakes it.
    fn asleep(&self) -> bool {
        #[cfg(any(feature = "quic", feature = "serial"))]
        {
            self.asleep
        }
        #[cfg(not(any(feature = "quic", feature = "serial")))]
        {
            false
        }
    }

    /// Have the port sleep or not, in a build where one may.
    fn sleep(&mut self, asleep: bool) {
        #[cfg(any(feature = "quic", feature = "serial"))]
        {
            self.asleep = asleep;
        }
        #[cfg(not(any(feature = "quic", feature = "serial")))]
        {
            let _ = asleep;
        }
    }
}

/// A port the open could not listen on, listened on again at `at_us` on the session's clock and at
/// `pace` from then on, as zenoh binds a listener that need not hold its open back
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `self.spawn_add_listener(endpoint, retry_config).await`).
#[cfg(feature = "listen-in-background")]
#[derive(Clone, Copy)]
struct Unbound {
    row: usize,
    pace: RetryPace,
    at_us: u64,
}

/// Where a port the session holds stands ([`Listening::state`]).
#[cfg(feature = "listen")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PortState {
    /// It listens, and is asked for connections.
    Listening,
    /// Its open was under way when it was kept: its listener is asked how the open went at each
    /// step, and for no connection before it listens.
    UnderWay,
    /// Its open was refused after the session listened on it (`Accepted::Refused`), and the
    /// session has not said yet whether it listens on it again or lets go of it.
    Refused,
    /// It is listened on again at this time, in microseconds of the session's clock; its
    /// listener, refused, is asked for nothing.
    Again(u64),
}

/// What a link taken off a port came to ([`LinkSupervisor::accept_at`]).
#[cfg(feature = "listen")]
// A path's text is held in place up to MAX_LOCATOR_LEN, with a heap or without one, so the
// variants that name a path are as large as the bound; a value of this type is a step's, on the
// stack, never a table's row, and boxing the large ones would take the heap a fixed build has not.
#[allow(clippy::large_enum_variant)]
pub enum Accepted<P: SharedPump<N>, N: CountKind = OneTask> {
    /// A connection, with the endpoint its port is stated for and the port's row in the list the
    /// session listens on.
    Link(OpenedLink<P, N>, Option<DialEndpoint>, usize),
    /// No connection waits on the port now, no wait found it ready since it last had none, the
    /// stack had nothing left to take one with, or the ports are held
    /// (`LinkSupervisor::hold_ports`).
    Idle,
    /// The port is broken for good, and let go of.
    Broken,
    /// The port's open, under way when it was kept, was refused: it never listened. It is kept,
    /// asked for nothing, until the session listens on it again
    /// ([`LinkSupervisor::listen_again_at`]) or lets go of it ([`LinkSupervisor::let_go_port`]).
    /// Its row in the list the session listens on, and why its stack refused it.
    Refused(usize, LinkOpenError),
}

/// Put `wait` in `waits` within the room reserved for it, or say there was none: the buffer is
/// never grown, so a read after the open allocates nothing.
fn put_wait(waits: &mut Vec<LinkWait>, wait: LinkWait) -> bool {
    let len = waits.len();
    let Some(row) = waits.spare_capacity_mut().first_mut() else {
        return false;
    };
    row.write(wait);
    // SAFETY: the row past the last one was written just above, and lies within the capacity.
    // A spare row exists, so `len` is below the capacity and one more does not overflow.
    unsafe { waits.set_len(len.saturating_add(1)) };
    true
}

/// The rows of a session's face table a read's wait passes over ([`LinkSupervisor::idle_wait`]):
/// each lent to a step of its face under way on another thread, which gives the row back once its
/// step is done. A wait on such a face's input, or a look at what its link holds, finds what that
/// step is reading, and ends at once for nothing the waiting thread may read. A session with one
/// reader lends none ([`NoRowsLent`]), and its wait reads no word.
pub trait RowsLent: Copy {
    /// Whether no row is lent.
    fn none(self) -> bool;

    /// Whether the row `at` is lent.
    fn holds(self, at: usize) -> bool;
}

/// No row lent: the wait of a session with one reader.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoRowsLent;

impl RowsLent for NoRowsLent {
    #[inline(always)]
    fn none(self) -> bool {
        true
    }

    #[inline(always)]
    fn holds(self, _at: usize) -> bool {
        false
    }
}

/// The faces a read's wait is gathered over ([`LinkSupervisor::idle_wait`]): the session's table of
/// faces, each face whose row is lent to a step on another thread ([`RowsLent`]) passed over.
pub struct WaitedFaces<'a, P, R> {
    table: &'a P,
    lent: R,
}

impl<'a, P> WaitedFaces<'a, P, NoRowsLent> {
    /// Every face of `table`: the wait of a session with one reader.
    pub fn every(table: &'a P) -> Self {
        Self {
            table,
            lent: NoRowsLent,
        }
    }
}

impl<'a, P, R: RowsLent> WaitedFaces<'a, P, R> {
    /// The faces of `table` whose rows `lent` does not hold.
    pub fn beside(table: &'a P, lent: R) -> Self {
        Self { table, lent }
    }
}

/// The rows lent as bits of words, the row `at` the bit `at % 64` of the word `at / 64`: a row
/// past the words is not lent.
#[derive(Clone, Copy, Debug)]
pub struct LentRows<'a>(&'a [u64]);

impl<'a> LentRows<'a> {
    /// The rows whose bits `words` holds.
    pub const fn of(words: &'a [u64]) -> Self {
        Self(words)
    }
}

impl RowsLent for LentRows<'_> {
    #[inline]
    fn none(self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }

    #[inline]
    fn holds(self, at: usize) -> bool {
        self.0
            .get(at / 64)
            .is_some_and(|word| (*word >> (at % 64)) & 1 != 0)
    }
}

/// What a read waits for before it steps the session, with nothing of the session held.
pub enum IdleWait {
    /// Nothing: a link holds input already, or its own loop waits for it.
    None,
    /// The next input of any of these links, or the next connection on any of these ports, or
    /// room on a link that asks for it as well, or a wake of their stack's waited on beside them,
    /// for at most `us` microseconds.
    Input {
        /// The links, ports and wakes waited on, kept whole across the wait, which moves those it
        /// found ready to the front.
        on: Vec<LinkWait>,
        /// The longest the wait takes, in microseconds of the session's clock, converted only by
        /// the stack that waits ([`LinkWaits::wait`]); `0` is a look that waits for nothing.
        us: u64,
        /// How many of `on`, from its first, the wait found ready ([`IdleWait::found`]): every
        /// entry until the wait is made, as a look that waited for nothing reads every one.
        found: usize,
    },
    /// Nothing to wait on: the next dial, or the next look at a port that gives no wait, for at
    /// most this many microseconds.
    Sleep(u64),
}

impl IdleWait {
    /// A wait on `on` for at most `us` microseconds, not made yet: every entry counts as found
    /// until it is.
    pub fn on(on: Vec<LinkWait>, us: u64) -> Self {
        let found = on.len();
        IdleWait::Input { on, us, found }
    }

    /// The entries the wait found ready (its `found`): every entry of a wait not
    /// made yet, none of one on no entry.
    pub fn found(&self) -> &[LinkWait] {
        match self {
            IdleWait::Input { on, found, .. } => on.get(..*found).unwrap_or(on),
            _ => &[],
        }
    }

    /// Wait on the links and ports with `waits`, the waits of their stack
    /// ([`SessionLinks::waits`]), sleeping with `sleep` (microseconds) where there is nothing to
    /// wait on. The wait keeps the buffer it was made in whole, for the reader to tell what it
    /// found ([`LinkSupervisor::seen`]) and put back ([`WaitRoom::put_back`]) or wait on again: in a build with ports or
    /// groups, naming the entries the stack found ready ([`LinkWaits::wait_ready`],
    /// [`Self::found`]), which only such a build reads; in one without, every entry. Out of line:
    /// a session's open and each of its reads wait.
    #[inline(never)]
    pub fn wait(&mut self, waits: &impl LinkWaits, sleep: impl FnOnce(u64)) {
        match self {
            IdleWait::None => {}
            IdleWait::Input { on, us, found } => {
                #[cfg(any(feature = "listen", feature = "group"))]
                {
                    *found = waits.wait_ready(on, *us).min(on.len());
                }
                #[cfg(not(any(feature = "listen", feature = "group")))]
                {
                    waits.wait(on, *us);
                    *found = on.len();
                }
            }
            IdleWait::Sleep(us) => sleep(*us),
        }
    }
}

/// What a publish that waits for an outbound slot waits on ([`LinkSupervisor::owing_waits`]), in
/// the publishing thread's own frame: publishes on several threads may wait at once, each with
/// nothing of the session held, so none shares a buffer of the session's, and none takes one of
/// the heap. The wait is for the first of them where other threads send and a look is a tick, for
/// room on any of them where none does, and the write that follows looks at every link,
/// so the room is the faces a session holds (`MAX_FACES` and the dial role's), each link's ring
/// its own.
pub type OwingWaits = BoundedVec<
    LinkWait,
    {
        let faces = caps::MAX_FACES;
        faces.saturating_add(1)
    },
    Static,
>;

/// The faces of a session by their places, as the session core's table of its faces holds them:
/// each place's record of its face ([`TablePlace`]) beside the face's row and what its watchers
/// are still to be told, the dial role's face at the first place, never taken out, and each face
/// taken beside it at a place it keeps until it is taken out. The supervisor is behaviour over
/// this table and holds no face of its own: each of its methods that reads or changes a face is
/// handed the table.
pub trait FacePlaces<F: FaceRecord<N>, N: CountKind = OneTask> {
    /// Whether the table holds faces beside the dial role's. One that does not holds that face
    /// alone; what differs by it is said by the provided methods below, each known when compiled.
    const TAKES: bool;

    /// The role the face at place `at` is read in: the dial role's at the first place and at
    /// every place of a table that takes no face beside it, taken at the others. A build that
    /// opens no port reads every face in the dial role's (`LinkSupervisor::read_face`).
    #[inline(always)]
    fn role_at(at: usize) -> LinkRole {
        if cfg!(feature = "listen") && Self::TAKES && at != 0 {
            LinkRole::Taken
        } else {
            LinkRole::Dial
        }
    }

    /// A role read out of line, as the table knows it when compiled: a table of the dial role's
    /// face alone holds no other role.
    #[inline(always)]
    fn known_role(role: LinkRole) -> LinkRole {
        if Self::TAKES {
            role
        } else {
            LinkRole::Dial
        }
    }

    /// Whether another face of the table can hold the node a face reached: never in a table of
    /// the dial role's face alone.
    #[inline(always)]
    fn shares_nodes() -> bool {
        Self::TAKES
    }

    /// Whether ending the faces tells each peer apart and drains the closes side by side
    /// (`LinkSupervisor::end_faces`): never in a table of one face, whose link's own end tells
    /// its peer and drains the close, nor where the peers are not to be told.
    #[inline(always)]
    fn closes_side_by_side(tells_peers: bool) -> bool {
        Self::TAKES && tells_peers
    }

    /// The stack's dial each place's row of the dials holds while the face at it dials
    /// ([`SessionLinks::Dial`]).
    type Dial;

    /// How many places the table has, held or free.
    fn places(&self) -> usize;

    /// The kind of face place `at` holds, `None` for a free place or one past the places: what
    /// says a place is a group's, which holds no face record.
    fn kind(&self, at: usize) -> Option<face_table::FaceKind>;

    /// The face at place `at`, while one holds it.
    fn face(&self, at: usize) -> Option<&F>;

    /// The face at place `at`, while one holds it, to change.
    fn face_mut(&mut self, at: usize) -> Option<&mut F>;

    /// The face at place `at`, while one holds it, with the rest of its place.
    fn place(&self, at: usize) -> Option<PlaceRef<'_, F, Self::Dial, N>>;

    /// [`Self::place`], to change the face and the rest of its place, each borrowed apart.
    fn place_mut(&mut self, at: usize) -> Option<PlaceMut<'_, F, Self::Dial, N>>;

    /// Each face with its place and the rest of its place, in the order of their places.
    fn placed<'a>(&'a self) -> impl Iterator<Item = (usize, PlaceRef<'a, F, Self::Dial, N>)>
    where
        F: 'a,
        Self::Dial: 'a;

    /// Each face with its place, in the order of their places.
    fn placed_faces<'a>(&'a self) -> impl Iterator<Item = (usize, &'a F)>
    where
        F: 'a,
        Self::Dial: 'a,
    {
        self.placed().map(|(at, place)| (at, place.face))
    }

    /// The faces in the order of their places, the dial role's first.
    fn faces<'a>(&'a self) -> impl Iterator<Item = &'a F>
    where
        F: 'a,
        Self::Dial: 'a,
    {
        self.placed().map(|(_, place)| place.face)
    }

    /// [`Self::placed`], to change each face and the rest of its place.
    fn placed_mut<'a>(
        &'a mut self,
    ) -> impl Iterator<Item = (usize, PlaceMut<'a, F, Self::Dial, N>)>
    where
        F: 'a,
        Self::Dial: 'a;

    /// The place `at`, held by the session and free of a face, to put a face in or build one in
    /// where it lies; `None` at the dial role's place, at a place a face holds, at a group's place,
    /// at a place the session holds no row at, and past the table.
    fn vacant(&mut self, at: usize) -> Option<VacantPlace<'_, F>>;

    /// Drop the face at `at` where it lies, and its dial, the place's row staying the session's:
    /// whether one was there. The dial role's is never dropped.
    fn free(&mut self, at: usize) -> bool;

    /// Let every place but the dial role's go, the face it holds with it: what the end of the
    /// session's links leaves of its faces.
    fn keep_dial_only(&mut self);

    /// The faces the table holds beside one of its places ([`Self::split_face`]).
    type Beside<'a>: Iterator<Item = &'a F> + Clone
    where
        Self: 'a,
        F: 'a;

    /// The face at place `at`, while one holds it, to change, with every other face the table
    /// holds, to read: what a face's own part is written by while the other faces' parts are read.
    fn split_face(&mut self, at: usize) -> Option<(&mut F, Self::Beside<'_>)>;
}

/// A held place of a face table, read: the face, its row, what its watchers are still to be told
/// and its row of the dials, each a field of the one place.
pub struct PlaceRef<'a, F: FaceRecord<N>, D, N: CountKind = OneTask> {
    /// The face's record.
    pub face: &'a F,
    /// The face's row.
    pub row: &'a F::Row,
    /// What the face's watchers are still to be told of it.
    pub told: &'a F::Told,
    /// What the face's life left of its link.
    pub up: &'a FaceUp,
    /// The dial under way of the face, while it dials.
    pub dials: &'a DialPlace<D>,
}

/// A held place of a face table, to change: [`PlaceRef`]'s fields, each borrowed apart.
pub struct PlaceMut<'a, F: FaceRecord<N>, D, N: CountKind = OneTask> {
    /// The face's record.
    pub face: &'a mut F,
    /// The face's row.
    pub row: &'a mut F::Row,
    /// What the face's watchers are still to be told of it.
    pub told: &'a mut F::Told,
    /// What the face's life left of its link.
    pub up: &'a mut FaceUp,
    /// The dial under way of the face, while it dials.
    pub dials: &'a mut DialPlace<D>,
}

/// The record column of a place of the session core's face table: a face or none, in storage the
/// face is built in where it lies, so a face whose largest part is built in place
/// ([`VacantPlace::fill`]) is moved by nothing, and the place's row of the dials, which holds a dial
/// only while the face at the place dials. The first place holds the dial role's face from the
/// table's making to its drop.
pub struct TablePlace<F, D> {
    held: bool,
    face: MaybeUninit<F>,
    row: DialPlace<D>,
}

impl<F, D> TablePlace<F, D> {
    /// A place no face holds: what the column of a place taken for a face still being built
    /// holds.
    pub fn free() -> Self {
        Self {
            held: false,
            face: MaybeUninit::uninit(),
            row: None,
        }
    }

    /// Write at `place` a place that holds the face `make` builds where it lies: the dial role's,
    /// written as its place is.
    ///
    /// # Safety
    /// `place` is aligned and valid for writes of a place, and reached by nothing else during the
    /// call; `make` writes a whole face into the place it is handed.
    pub unsafe fn write_holding(place: *mut Self, make: impl FnOnce(&mut MaybeUninit<F>)) {
        // SAFETY: the caller's contract, for each field, each written once; `held` is set last,
        // once `make` wrote the face whole.
        unsafe {
            core::ptr::addr_of_mut!((*place).row).write(None);
            make(&mut *core::ptr::addr_of_mut!((*place).face));
            core::ptr::addr_of_mut!((*place).held).write(true);
        }
    }

    /// Whether the place holds a face.
    pub fn holds(&self) -> bool {
        self.held
    }

    /// The face the place holds.
    pub fn get(&self) -> Option<&F> {
        // SAFETY: `held` is set only once the face is written whole (`write_holding`,
        // `VacantPlace::put`, `VacantPlace::fill`), and cleared only where it is dropped.
        self.held.then(|| unsafe { self.face.assume_init_ref() })
    }

    /// The face the place holds, to change.
    pub fn get_mut(&mut self) -> Option<&mut F> {
        if !self.held {
            return None;
        }
        // SAFETY: as `get`.
        Some(unsafe { self.face.assume_init_mut() })
    }

    /// The face the place holds, with the place's row of the dials.
    fn face_and_row(&self) -> Option<(&F, &DialPlace<D>)> {
        Some((self.get()?, &self.row))
    }

    /// The face the place holds, with the place's row of the dials, to change.
    fn face_and_row_mut(&mut self) -> Option<(&mut F, &mut DialPlace<D>)> {
        if !self.held {
            return None;
        }
        // SAFETY: as `get`.
        Some((unsafe { self.face.assume_init_mut() }, &mut self.row))
    }

    /// The place, to put a face in or build one in where it lies, while it holds none.
    fn vacant(&mut self) -> Option<VacantPlace<'_, F>> {
        if self.held {
            return None;
        }
        Some(VacantPlace {
            held: &mut self.held,
            face: &mut self.face,
        })
    }

    /// Drop the face the place holds, where it lies, and its dial: whether a face was there.
    // Out of line: a face is taken out where it lies (`FacePlaces::free`, the table's drop)
    // through this one body, whose drop of the face is the face's whole record.
    #[inline(never)]
    fn clear(&mut self) -> bool {
        // The next face at the place holds no dial.
        Dial::let_go_in(&mut self.row);
        if !core::mem::take(&mut self.held) {
            return false;
        }
        // SAFETY: `held` was set, so the face is whole (`get`); it is cleared before the drop,
        // so the face is dropped once.
        unsafe { self.face.assume_init_drop() };
        true
    }
}

impl<F, D> Drop for TablePlace<F, D> {
    fn drop(&mut self) {
        self.clear();
    }
}

/// A free place of a face table ([`FacePlaces::vacant`]), to put a face in or build one in where
/// it lies. A place left with no face stays free.
pub struct VacantPlace<'a, F> {
    held: &'a mut bool,
    face: &'a mut MaybeUninit<F>,
}

impl<'a, F> VacantPlace<'a, F> {
    /// Put `face` in the place.
    pub fn put(self, face: F) -> &'a mut F {
        let face = self.face.write(face);
        *self.held = true;
        face
    }

    /// Build a face in the place with `make`, which writes it whole where it lies and lends it,
    /// so no caller moves it. `None`, the place left free, when `make` lends a face it did not
    /// build in the place it was given: safe code lends the place only once it has written it.
    pub fn fill(self, make: impl FnOnce(&mut MaybeUninit<F>) -> &mut F) -> Option<&'a mut F> {
        let at: *const F = self.face.as_ptr();
        let made = make(self.face);
        if !core::ptr::eq(made, at) {
            return None;
        }
        *self.held = true;
        Some(made)
    }
}

/// A place of the session core's face table whose record column is a [`TablePlace`].
type CorePlace<F, D, N> =
    CoreFacePlace<<F as FaceRecord<N>>::Row, <F as FaceRecord<N>>::Told, TablePlace<F, D>>;

/// The faces the session core's table holds beside one of its places, each read off its record
/// column.
pub type BesideFaces<'a, F, D, N, S> = core::iter::FilterMap<
    face_table::Beside<'a, CorePlace<F, D, N>, S>,
    fn(&'a CorePlace<F, D, N>) -> Option<&'a F>,
>;

/// A held face of a place of the session core's table, read: `None` while the place holds a row
/// and no face.
fn place_ref<F: FaceRecord<N>, D, N: CountKind>(
    place: &CorePlace<F, D, N>,
) -> Option<PlaceRef<'_, F, D, N>> {
    let (face, dials) = place.record.face_and_row()?;
    Some(PlaceRef {
        face,
        row: &place.row,
        told: &place.told,
        up: &place.up,
        dials,
    })
}

/// [`place_ref`], to change: the place borrowed once and its fields apart.
fn place_mut<F: FaceRecord<N>, D, N: CountKind>(
    place: &mut CorePlace<F, D, N>,
) -> Option<PlaceMut<'_, F, D, N>> {
    let CoreFacePlace {
        row,
        told,
        up,
        record,
    } = place;
    let (face, dials) = record.face_and_row_mut()?;
    Some(PlaceMut {
        face,
        row,
        told,
        up,
        dials,
    })
}

/// The face a place of the session core's table holds, read off its record column.
fn face_of<F: FaceRecord<N>, D, N: CountKind>(place: &CorePlace<F, D, N>) -> Option<&F> {
    place.record.get()
}

impl<F, D, N, S, const P: usize, M, R> FacePlaces<F, N>
    for FaceTable<CorePlace<F, D, N>, S, P, M, R>
where
    F: FaceRecord<N>,
    N: CountKind,
    S: face_table::PlaceStore<CorePlace<F, D, N>>,
    R: face_table::FacePeerRows,
{
    const TAKES: bool = P > 1;

    type Dial = D;

    fn places(&self) -> usize {
        FaceTable::places(self)
    }

    fn kind(&self, at: usize) -> Option<face_table::FaceKind> {
        FaceTable::kind(self, at)
    }

    fn face(&self, at: usize) -> Option<&F> {
        FaceTable::get(self, at)?.record.get()
    }

    fn face_mut(&mut self, at: usize) -> Option<&mut F> {
        FaceTable::get_mut(self, at)?.record.get_mut()
    }

    fn place(&self, at: usize) -> Option<PlaceRef<'_, F, D, N>> {
        place_ref(FaceTable::get(self, at)?)
    }

    fn place_mut(&mut self, at: usize) -> Option<PlaceMut<'_, F, D, N>> {
        place_mut(FaceTable::get_mut(self, at)?)
    }

    fn placed<'a>(&'a self) -> impl Iterator<Item = (usize, PlaceRef<'a, F, D, N>)>
    where
        F: 'a,
        D: 'a,
    {
        self.held_places()
            .filter_map(|(at, place)| Some((at, place_ref(place)?)))
    }

    fn placed_mut<'a>(&'a mut self) -> impl Iterator<Item = (usize, PlaceMut<'a, F, D, N>)>
    where
        F: 'a,
        D: 'a,
    {
        self.held_places_mut()
            .filter_map(|(at, place)| Some((at, place_mut(place)?)))
    }

    fn vacant(&mut self, at: usize) -> Option<VacantPlace<'_, F>> {
        // A group's place holds no face record, and no face is put where a group lies.
        if at == 0 || FaceTable::kind(self, at) == Some(face_table::FaceKind::Group) {
            return None;
        }
        FaceTable::get_mut(self, at)?.record.vacant()
    }

    fn free(&mut self, at: usize) -> bool {
        if at == 0 {
            return false;
        }
        FaceTable::get_mut(self, at).is_some_and(|place| place.record.clear())
    }

    fn keep_dial_only(&mut self) {
        // Each place goes whole, its face's value dropped where it lies by the one body the table
        // lets a place go through, rather than its record first and the place after.
        for at in 1..FaceTable::places(self) {
            FaceTable::let_go(self, at);
        }
    }

    type Beside<'a>
        = BesideFaces<'a, F, D, N, S>
    where
        Self: 'a,
        F: 'a;

    fn split_face<'a>(&'a mut self, at: usize) -> Option<(&'a mut F, Self::Beside<'a>)> {
        let (place, beside) = FaceTable::split_mut(self, at)?;
        let face = place.record.get_mut()?;
        let read: fn(&'a CorePlace<F, D, N>) -> Option<&'a F> = face_of;
        Some((face, beside.filter_map(read)))
    }
}

/// The one buffer a read's waits are gathered in, reserved apart from the supervisor and held by
/// the session's one reader, which hands it to each wait it gathers ([`LinkSupervisor::idle_wait`])
/// and takes it back once it has told what the wait found ([`Self::put_back`]). A session's open
/// reserves it while what its arena lent is still whole, so a heap that refuses it refuses the open
/// before the links are handed their tables.
pub struct WaitRoom {
    /// The buffer, empty; `None` while a wait gathered in it is out.
    waits: Option<Vec<LinkWait>>,
}

impl WaitRoom {
    /// A room for `waits` waits a read makes at once, reserved now; `None` when the heap refuses
    /// it.
    pub fn reserved(waits: usize) -> Option<Self> {
        let mut waits_room = Vec::new();
        waits_room.try_reserve_exact(waits).ok()?;
        Some(Self {
            waits: Some(waits_room),
        })
    }

    /// Take back the buffer `wait` was gathered in, emptied, so the next wait gathers into it what
    /// it waits on then and nothing this one waited on. A wait that took no buffer (none, a
    /// sleep) leaves the room as it is.
    #[inline]
    pub fn put_back(&mut self, wait: IdleWait) {
        if let IdleWait::Input { mut on, .. } = wait {
            on.clear();
            self.waits = Some(on);
        }
    }

    /// Whether the buffer is in the room, no wait gathered in it out.
    pub fn holds_buffer(&self) -> bool {
        self.waits.is_some()
    }
}

/// A session's faces, dials and ports over the network `L`, each face kept as the session's
/// record `F` at a place of its own in the table `P`. The first place is the dial role's face's,
/// which is never taken out.
pub struct LinkSupervisor<L: SessionLinks<N>, F, N: CountKind = OneTask> {
    links: L,
    /// The ports the session listens on, one row for each endpoint the configuration lists
    /// ([`Self::count_ports`]), taken of the allocator at the first port and never grown.
    #[cfg(feature = "listen")]
    listeners: BoundedVec<Listening<L::Listener>, ENDPOINT_TEXT_ROWS, OnUse>,
    /// Whether the ports are held ([`Self::hold_ports`]): no connection is taken off them and no
    /// wait names them, so a connection that arrives meanwhile waits on its port.
    #[cfg(feature = "listen")]
    ports_held: bool,
    /// What each port is given to wake when work of its own moves where no wait on it finds it
    /// ([`Self::wake_links_with`]): the session's wake, once its owner gave it. Only a port whose
    /// own work moves apart from its wait (a QUIC endpoint's, a serial line a link gives back)
    /// takes it, so a build with none holds no waker.
    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    port_waker: Option<core::task::Waker>,
    /// The ports the open could not listen on and listens on again behind it, each with no
    /// listener until one opens ([`Self::listen_again_at`]).
    #[cfg(feature = "listen-in-background")]
    unbound: BoundedVec<Unbound, ENDPOINT_TEXT_ROWS, OnUse>,
    next_face: FaceId,
    /// How often a face or a port was reached to be changed, or a port came to be asked: what a
    /// session that moved its links on compares, to move them again only once one may have
    /// changed ([`Self::moves`]). Wraps; only its change is read.
    moves: u32,
    /// The node the dial role's face stands by for while another face holds it: read where its
    /// handshake ended, kept until no other face holds the node. Only the dial role stands by.
    #[cfg(feature = "listen")]
    stood_by: Option<SessionZid>,
    /// Whether no link has reached the node stood by for: the stand-by began where the dial
    /// role's handshake was cut, beside links still in their own, and no handshake completed at
    /// the node since. Such a node, once no face holds it, is not free but unreached
    /// (`LinkInput::NodeUnreached`).
    #[cfg(feature = "listen")]
    unreached: bool,
    /// The session's own node and the `link-tie-order` two links to one node are judged by
    /// (`Self::tie_links_by`): the order both ends read alike. Until the session tells it, its
    /// node is none, which orders below every zid in either order, so no order is read.
    #[cfg(feature = "listen")]
    tie: Option<(SessionZid, LinkTieOrder)>,
    /// Whether a second link to a node, gone the way of one that is up, is the session's link
    /// admission's to refuse (`Self::admit_links`): its `link-admission` policy. Until the
    /// session tells it, the build's.
    #[cfg(all(feature = "listen", feature = "link-admission"))]
    admits_links: bool,
    /// How often a face's link was put in, brought up or ended, or a face placed or taken out:
    /// equal at two reads, the faces whose links are up and how each names what it sends are as
    /// they were ([`Self::generation`]). A reach of a face to change what the session keeps of
    /// it, which each step makes, does not count. Wraps; only its change is read.
    generation: u64,
    /// The record each face is kept as, which the session's table of its faces holds and each
    /// method that reads a face is handed ([`FacePlaces`]), and how its links' handles are counted
    /// (`N`), which a build without `listen` names in no field: the supervisor names both.
    records: core::marker::PhantomData<fn() -> (F, N)>,
    /// `resource-snapshot` — what the links let go of had counted when they went, retired in the
    /// step that lets each go, so the session's reading never falls when a link does
    /// ([`Self::message_reading`]).
    #[cfg(feature = "resource-snapshot")]
    receive_ledger: BuildReceiveLedger,
}

impl<L: SessionLinks<N>, F: FaceRecord<N, Pump = L::Pump, Dial = L::Dial>, N: CountKind>
    LinkSupervisor<L, F, N>
{
    /// The supervisor of a session's faces over `links`. The faces are the session's table's,
    /// handed to each method that reads them; the ports are the open's, taken as it listens
    /// (`listen`); the buffer a read gathers its waits in is the reader's ([`WaitRoom`]). Faces
    /// taken after the dial role's are numbered from 1.
    pub fn new(links: L) -> Self {
        Self {
            links,
            #[cfg(feature = "listen")]
            listeners: BoundedVec::counted(ENDPOINT_TEXT_ROWS),
            #[cfg(feature = "listen")]
            ports_held: false,
            #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
            port_waker: None,
            #[cfg(feature = "listen-in-background")]
            unbound: BoundedVec::counted(ENDPOINT_TEXT_ROWS),
            next_face: 1,
            moves: 0,
            generation: 0,
            #[cfg(feature = "listen")]
            stood_by: None,
            #[cfg(feature = "listen")]
            unreached: false,
            #[cfg(feature = "listen")]
            tie: None,
            #[cfg(all(feature = "listen", feature = "link-admission"))]
            admits_links: true,
            records: core::marker::PhantomData,
            #[cfg(feature = "resource-snapshot")]
            receive_ledger: BuildReceiveLedger::new(),
        }
    }

    /// [`Self::new`] written at `place`, where it stays.
    ///
    /// # Safety
    /// `place` is aligned and valid for writes of a supervisor, and reached by nothing else during
    /// the call.
    pub unsafe fn init_at(place: *mut Self, links: L) {
        // SAFETY: the caller's contract: the place is aligned and valid for writes of a whole
        // supervisor, written once.
        unsafe { place.write(Self::new(links)) }
    }

    /// The network the links are opened on.
    pub fn links(&self) -> &L {
        &self.links
    }

    /// The face at place `at` of `faces`, while one holds it, to change what the session keeps of
    /// it: counted as a reach of a face ([`Self::moves`]).
    pub fn face_mut<'a, P: FacePlaces<F, N>>(
        &mut self,
        faces: &'a mut P,
        at: usize,
    ) -> Option<&'a mut F> {
        self.moved();
        faces.face_mut(at)
    }

    /// The place `at` of `faces`, while a face holds it, its face and the rest of the place each
    /// borrowed apart, to change: counted as a reach of a face ([`Self::moves`]).
    pub fn place_mut<'a, P: FacePlaces<F, N>>(
        &mut self,
        faces: &'a mut P,
        at: usize,
    ) -> Option<PlaceMut<'a, F, P::Dial, N>> {
        self.moved();
        faces.place_mut(at)
    }

    /// The faces of `faces` with their places, to change what the session keeps of each: counted
    /// as a reach of a face ([`Self::moves`]).
    pub fn faces_mut<'a, P: FacePlaces<F, N>>(
        &mut self,
        faces: &'a mut P,
    ) -> impl Iterator<Item = (usize, PlaceMut<'a, F, P::Dial, N>)>
    where
        F: 'a,
        P::Dial: 'a,
    {
        self.moved();
        faces.placed_mut()
    }

    /// `faces`, for a walk that names a face by its place and changes what the session keeps of
    /// it: counted as a reach of a face ([`Self::moves`]).
    pub fn places_mut<'a, P: FacePlaces<F, N>>(&mut self, faces: &'a mut P) -> &'a mut P {
        self.moved();
        faces
    }

    /// Judge two links to one node, the dial role's and one taken off a port, as the node
    /// `local` whose `link-tie-order` is `order` judges them (`Self::read_node`): told by the
    /// session at its open, before any link is read, so both ends of a pair keep the same link.
    #[cfg(feature = "listen")]
    pub fn tie_links_by(&mut self, local: SessionZid, order: LinkTieOrder) {
        self.tie = Some((local, order));
    }

    /// Judge a second link to a node, gone the way of one that is up, as the session's links are
    /// admitted: refused where `admits` (its `link-admission` policy), whose admission refuses
    /// it in its handshake, and a face of its own where not, as each link zenoh-pico's peer
    /// accepts or dials is a peer of its own. Told by the session at its open, as
    /// [`Self::tie_links_by`] is. A build without the admission keeps every such link.
    #[cfg(feature = "listen")]
    pub fn admit_links(&mut self, admits: bool) {
        #[cfg(feature = "link-admission")]
        {
            self.admits_links = admits;
        }
        #[cfg(not(feature = "link-admission"))]
        let _ = admits;
    }

    /// Whether a second link to a node, gone the way of one that is up, is refused
    /// ([`Self::admit_links`]).
    #[cfg(feature = "listen")]
    fn refuses_second_links(&self) -> bool {
        #[cfg(feature = "link-admission")]
        {
            self.admits_links
        }
        #[cfg(not(feature = "link-admission"))]
        {
            false
        }
    }

    /// `resource-snapshot` — what the receive paths of the faces' links have counted, those held
    /// now and those let go of, as one reading that only grows: a reader takes windows by
    /// subtracting two readings. Asked under the lock the links are let go of under, a link that
    /// goes is in the retired total or among the links held, never in both or in neither.
    #[cfg(feature = "resource-snapshot")]
    pub fn message_reading<P: FacePlaces<F, N>>(&self, faces: &P) -> BuildMessageReading {
        self.receive_ledger.total(
            faces
                .placed()
                .filter_map(|(_, place)| counted(place.face.link())),
        )
    }

    /// The count of the reaches of a face or a port to change it, and of the ports that came to
    /// be asked, since the session began: equal at two reads, no face and no port was changed
    /// through the supervisor between them, and a face's link moved on only by its task, whose
    /// end the session's runtime counts (`CoopLocalSet::tasks_ended`).
    pub fn moves(&self) -> u32 {
        self.moves
    }

    /// Count one reach of a face or a port to change it ([`Self::moves`]).
    fn moved(&mut self) {
        self.moves = self.moves.wrapping_add(1);
    }

    /// The count of the changes of the faces' links since the session began: what a send planned
    /// over the links that were up reads to know the plan still holds. Equal at two reads, no
    /// face's link was put in, brought up or ended, and no face placed or taken out, between them.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Count one change of the faces' links ([`Self::generation`]).
    fn regenerated(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    /// Whether a port is to be asked at the next step: one that listens and is asked at every
    /// step or that a wait found ready (`accept_at`), unless the ports are held
    /// (`Self::hold_ports`); one whose open is under way; and one whose refusal the session
    /// has not judged yet. A port to be listened on again is due at its time instead
    /// (`Self::ports_again_us`), so a session that waits for it is not stepped before. Never
    /// in a build without `listen`, which holds no port.
    pub fn ports_to_ask(&self) -> bool {
        #[cfg(feature = "listen")]
        {
            self.listeners
                .iter()
                .any(|listening| match listening.state {
                    PortState::Listening => {
                        !self.ports_held
                            && ((listening.on.is_none() && !listening.asleep()) || listening.ready)
                    }
                    PortState::UnderWay | PortState::Refused => true,
                    PortState::Again(_) => false,
                })
        }
        #[cfg(not(feature = "listen"))]
        {
            false
        }
    }

    /// The number the next face taken is known by.
    pub fn next_face_id(&self) -> FaceId {
        self.next_face
    }

    /// The number [`Self::next_face_id`] answered is taken.
    pub fn advance_face_id(&mut self) {
        self.next_face = self.next_face.saturating_add(1);
    }

    /// Put `face` at the free place `at` of `faces`, which it keeps until it is dropped; handed
    /// back at the dial role's place, at a place another face holds, and past the table.
    pub fn place_face<P: FacePlaces<F, N>>(
        &mut self,
        faces: &mut P,
        at: usize,
        face: F,
    ) -> Result<(), F> {
        match self.vacant_place(faces, at) {
            Some(place) => {
                place.put(face);
                Ok(())
            }
            None => Err(face),
        }
    }

    /// The free place `at` of `faces`, to build a face in where it lies ([`VacantPlace::fill`]),
    /// which it keeps until it is dropped; `None` at the dial role's place, at a place another
    /// face holds, and past the table.
    pub fn vacant_place<'a, P: FacePlaces<F, N>>(
        &mut self,
        faces: &'a mut P,
        at: usize,
    ) -> Option<VacantPlace<'a, F>> {
        self.moved();
        self.regenerated();
        faces.vacant(at)
    }

    /// Drop the face at `at` of `faces` where it lies, its place free of a face from then, its row
    /// the session's to let go of after: the number it was known by. The dial role's, at the
    /// first, is never dropped. No other face moves.
    pub fn drop_face<P: FacePlaces<F, N>>(&mut self, faces: &mut P, at: usize) -> Option<FaceId> {
        self.moved();
        self.regenerated();
        let place = faces.place(at)?;
        let id = place.face.id(place.row)?;
        // Read before the face goes, and retired only if it went: the dial role's never does.
        #[cfg(feature = "resource-snapshot")]
        let gone = counted(place.face.link());
        // The face's dial, if it dialled, goes with it from its place's row.
        let freed = faces.free(at);
        #[cfg(feature = "resource-snapshot")]
        if let Some(gone) = gone.filter(|_| freed) {
            self.receive_ledger.retire(&gone);
        }
        freed.then_some(id)
    }

    /// Begin a dial of `peer`'s endpoint over these links, which the network answers later: of
    /// the address it names, or of the first address of the host it names that the network
    /// begins, the rest kept for the dial to pass to with `dial-in-flight` ([`crate::dial`]).
    /// Refused with why when the endpoint does not read, names a host no dial of a name reaches
    /// over these links, or the network refuses every address at once; the caller names the
    /// endpoint.
    // Always inlined: the dial's one body is `crate::dial::begin`, out of line and cold.
    #[inline(always)]
    pub fn begin_dial(&self, peer: DialPeer<'_>) -> Result<Begun<L::Dial>, Refusal> {
        crate::dial::begin::<N, L>(peer, &self.links)
    }

    /// [`Self::begin_dial`] over the stack a link stated to ride `carrier` rides
    /// (`SessionLinks::begin_dial_on`, `link-settings`).
    #[cfg(feature = "link-settings")]
    #[inline(always)]
    pub fn begin_dial_on(
        &self,
        peer: DialPeer<'_>,
        carrier: wz_session_core::link_settings::LinkCarrier,
    ) -> Result<Begun<L::Dial>, Refusal> {
        self.links.begin_dial_on(peer, carrier)
    }

    /// Hold a row for each of the `rows` ports the session's configuration lists, as the open
    /// counts them before it listens on the first; until then the build's bound,
    /// [`ENDPOINT_TEXT_ROWS`]. A supervisor that listens already keeps its rows.
    #[cfg(feature = "listen")]
    pub fn count_ports(&mut self, rows: usize) {
        if self.listeners.is_empty() {
            self.listeners = BoundedVec::counted(rows);
        }
    }

    /// Listen on `at`, read from `text`, the port in `row` of the list the session listens on,
    /// whose links are stated for the endpoint in row `endpoint` of the session's texts when the
    /// session states one. The stack is handed the text (`SessionLinks::open_listener_for`).
    /// [`LinkOpenError::Exhausted`], the stack not asked, when every row the ports were counted
    /// ([`Self::count_ports`]) holds one, or the allocator has no room for the rows.
    #[cfg(feature = "listen")]
    pub fn listen(
        &mut self,
        at: Locator,
        text: &str,
        row: usize,
        endpoint: Option<usize>,
    ) -> Result<(), LinkOpenError> {
        if !self.room_for_port(row) {
            return Err(LinkOpenError::Exhausted);
        }
        let listener = self.links.open_listener_for(at, text)?;
        self.keep_listener(listener, row, endpoint)
    }

    /// [`Self::listen`] over the stack a link stated to ride `carrier` rides
    /// (`SessionLinks::open_listener_on`, `link-settings`).
    #[cfg(all(feature = "listen", feature = "link-settings"))]
    pub fn listen_on(
        &mut self,
        at: Locator,
        text: &str,
        row: usize,
        endpoint: Option<usize>,
        carrier: wz_session_core::link_settings::LinkCarrier,
    ) -> Result<(), LinkOpenError> {
        if !self.room_for_port(row) {
            return Err(LinkOpenError::Exhausted);
        }
        let listener = self.links.open_listener_on(at, text, carrier)?;
        self.keep_listener(listener, row, endpoint)
    }

    /// Whether the port in `row` has a row to be kept in: the row it already holds where it is
    /// listened on again, or a new one the ports were counted ([`Self::count_ports`]).
    #[cfg(feature = "listen")]
    fn room_for_port(&mut self, row: usize) -> bool {
        self.listeners.iter().any(|listening| listening.row == row) || self.listeners.make_room()
    }

    /// Keep `listener`, the port in `row`, its links stated for the endpoint in row `endpoint`.
    #[cfg(feature = "listen")]
    /// A port listened on again takes the place of the one refused in its row, which keeps its
    /// pace until it listens, so the ports the open made room for are all the session holds.
    fn keep_listener(
        &mut self,
        listener: L::Listener,
        row: usize,
        endpoint: Option<usize>,
    ) -> Result<(), LinkOpenError> {
        self.moved();
        #[cfg(any(feature = "quic", feature = "serial"))]
        if let Some(waker) = &self.port_waker {
            listener.wake_on_progress(waker);
        }
        #[cfg(feature = "listen-in-background")]
        let behind = self.take_unbound(row);
        let state = match listener.opening() {
            PortOpen::Listening => PortState::Listening,
            PortOpen::UnderWay | PortOpen::Refused(_) => PortState::UnderWay,
        };
        // A port first listened on behind the open keeps the pace its refusals left until it
        // listens, as a port listened on again in its row does.
        #[cfg(feature = "listen-in-background")]
        let pace = behind.filter(|_| state != PortState::Listening);
        #[cfg(not(feature = "listen-in-background"))]
        let pace = None;
        if let Some(again) = self
            .listeners
            .iter_mut()
            .find(|listening| listening.row == row)
        {
            again.listener = listener;
            again.endpoint = endpoint;
            again.on = None;
            again.ready = false;
            again.sleep(false);
            again.state = state;
            if state == PortState::Listening {
                again.pace = None;
            }
            return Ok(());
        }
        self.listeners
            .push(Listening {
                listener,
                row,
                endpoint,
                on: None,
                ready: false,
                #[cfg(any(feature = "quic", feature = "serial"))]
                asleep: false,
                state,
                pace,
            })
            .map_err(|_| LinkOpenError::Exhausted)
    }

    /// Have every port the session listens on, and each it listens on from now on, wake `waker`
    /// when work of its own moves where no wait on the port finds it
    /// (`LinkListener::wake_on_progress`), and so each link the stack dials from now on
    /// (`SessionLinks::wake_on_progress`). The session's wake is what its owner gives, before
    /// it dials: a wait that finds it gathers the session's wait anew, which asks each port how
    /// it stands and reads each link's stack.
    #[cfg(any(feature = "quic", all(feature = "listen", feature = "serial")))]
    pub fn wake_links_with(&mut self, waker: core::task::Waker) {
        #[cfg(feature = "quic")]
        self.links.wake_on_progress(&waker);
        #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
        {
            for listening in self.listeners.iter() {
                listening.listener.wake_on_progress(&waker);
            }
            self.port_waker = Some(waker);
        }
    }

    /// Let go of the port in `row` the open could not listen on, kept apart
    /// ([`Self::listen_again_at`]), and answer the pace its refusals left.
    #[cfg(feature = "listen-in-background")]
    fn take_unbound(&mut self, row: usize) -> Option<RetryPace> {
        let pace = self
            .unbound
            .iter()
            .find(|unbound| unbound.row == row)
            .map(|unbound| unbound.pace);
        self.unbound.retain(|unbound| unbound.row != row);
        pace
    }

    /// Whether the port `listening` listens: one kept listening, or one under way its stack has
    /// since answered listens. One refused, or to be listened on again, does not.
    #[cfg(feature = "listen")]
    fn port_listens(listening: &Listening<L::Listener>) -> bool {
        match listening.state {
            PortState::Listening => true,
            PortState::UnderWay => listening.listener.opening() == PortOpen::Listening,
            PortState::Refused | PortState::Again(_) => false,
        }
    }

    /// Whether a port of the session listens (`Self::port_listens`): never in a build without
    /// `listen`.
    pub fn ports_listening(&self) -> bool {
        #[cfg(feature = "listen")]
        {
            self.listeners.iter().any(Self::port_listens)
        }
        #[cfg(not(feature = "listen"))]
        {
            false
        }
    }

    /// The pace the port in `row` is listened on again at, kept from its first refusal after the
    /// session listened on it until it listens; `None` for a port refused for the first time.
    #[cfg(feature = "listen")]
    pub fn port_pace(&self, row: usize) -> Option<RetryPace> {
        #[cfg(feature = "listen-in-background")]
        if let Some(unbound) = self.unbound.iter().find(|unbound| unbound.row == row) {
            return Some(unbound.pace);
        }
        self.listeners
            .iter()
            .find(|listening| listening.row == row)
            .and_then(|listening| listening.pace)
    }

    /// Listen on the port in `row`, whose open was refused, again at `at_us`, on the session's
    /// clock, at `pace` from then on: until then it is asked for nothing, and the session asks
    /// for it once its time came ([`Self::port_due_again`]).
    #[cfg(feature = "listen")]
    pub fn listen_again_at(&mut self, row: usize, pace: RetryPace, at_us: u64) {
        let Some(listening) = self
            .listeners
            .iter_mut()
            .find(|listening| listening.row == row)
        else {
            #[cfg(feature = "listen-in-background")]
            self.keep_unbound(Unbound { row, pace, at_us });
            return;
        };
        listening.state = PortState::Again(at_us);
        listening.pace = Some(pace);
        listening.on = None;
        listening.ready = false;
        listening.sleep(false);
        self.moves = self.moves.wrapping_add(1);
    }

    /// Keep `again`, a port that never listened and so has no listener to hold its row, apart
    /// from the ports that did, in its row's place where it is kept already. With no room left
    /// it is not kept, and the session goes on without it, as with a retry that is over.
    #[cfg(feature = "listen-in-background")]
    fn keep_unbound(&mut self, again: Unbound) {
        if let Some(unbound) = self
            .unbound
            .iter_mut()
            .find(|unbound| unbound.row == again.row)
        {
            *unbound = again;
        } else if self.unbound.make_room() {
            let _ = self.unbound.push(again);
        }
        self.moves = self.moves.wrapping_add(1);
    }

    /// Let go of the port in `row`.
    #[cfg(feature = "listen")]
    pub fn let_go_port(&mut self, row: usize) {
        self.moved();
        #[cfg(feature = "listen-in-background")]
        self.unbound.retain(|unbound| unbound.row != row);
        self.listeners.retain(|listening| listening.row != row);
    }

    /// The row of a port whose time to be listened on again came by `now_us`, on the session's
    /// clock.
    #[cfg(feature = "listen")]
    pub fn port_due_again(&self, now_us: u64) -> Option<usize> {
        #[cfg(feature = "listen-in-background")]
        if let Some(unbound) = self.unbound.iter().find(|unbound| unbound.at_us <= now_us) {
            return Some(unbound.row);
        }
        self.listeners
            .iter()
            .find_map(|listening| match listening.state {
                PortState::Again(at_us) if at_us <= now_us => Some(listening.row),
                _ => None,
            })
    }

    /// When the first port to be listened on again is, on the session's clock.
    // One body: the session's due and its wait each inlined the scan of the ports.
    #[cfg(feature = "listen")]
    #[inline(never)]
    pub fn ports_again_us(&self) -> Option<u64> {
        let listened = self
            .listeners
            .iter()
            .filter_map(|listening| match listening.state {
                PortState::Again(at_us) => Some(at_us),
                _ => None,
            });
        #[cfg(feature = "listen-in-background")]
        let listened = listened.chain(self.unbound.iter().map(|unbound| unbound.at_us));
        listened.min()
    }

    /// Whether the session holds any port, listening, under way, or to be listened on again:
    /// never in a build without `listen`.
    pub fn listens(&self) -> bool {
        #[cfg(feature = "listen-in-background")]
        if !self.unbound.is_empty() {
            return true;
        }
        #[cfg(feature = "listen")]
        {
            !self.listeners.is_empty()
        }
        #[cfg(not(feature = "listen"))]
        {
            false
        }
    }

    /// The locator each port that listens is bound to (`Self::port_listens`), with the port
    /// the stack chose where 0 was asked for.
    #[cfg(feature = "listen")]
    pub fn listening(&self) -> impl Iterator<Item = Locator> + '_ {
        self.listeners
            .iter()
            .filter(|listening| Self::port_listens(listening))
            .map(|listening| listening.listener.local())
    }

    /// Hold the ports while `held`, or let them go: a held port has no connection taken off it
    /// ([`Self::accept_at`]) and no wait names it ([`Self::idle_wait`]), so a connection that
    /// arrives meanwhile waits on the port, in its stack's queue of connections not yet taken,
    /// and none is taken only to be closed. What a session states while it runs as many
    /// handshakes of taken links as it takes at once, as zenoh-pico's accept task takes no
    /// connection while it runs the handshake of the one it took
    /// (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
    /// `ret = _z_unicast_handshake_listen(&param, ztu->_common._link,`). A change is a move of
    /// the ports ([`Self::moves`]). A session that listens on no port has none to hold: the
    /// call changes nothing and counts no move, which a read that settles on the count would
    /// otherwise be sent round again for.
    #[cfg(feature = "listen")]
    pub fn hold_ports(&mut self, held: bool) {
        if self.listeners.is_empty() {
            return;
        }
        if self.ports_held != held {
            self.ports_held = held;
            self.moved();
        }
    }

    /// Take a connection off the port at `at`: `None` past the last port, and `Idle` for a port
    /// that listens while the ports are held ([`Self::hold_ports`]). A port broken for good, or
    /// whose open under way was refused, is let go of, so the port after it is then at `at`. A
    /// port whose open is still under way is asked for no connection; its open is looked at
    /// held or not, so a refusal is answered while the handshakes run.
    #[cfg(feature = "listen")]
    pub fn accept_at(&mut self, at: usize) -> Option<Accepted<L::Pump, N>> {
        let listening = self.listeners.get_mut(at)?;
        match listening.state {
            PortState::Listening => {}
            PortState::UnderWay => match listening.listener.opening() {
                PortOpen::Listening => {
                    listening.state = PortState::Listening;
                    listening.pace = None;
                }
                PortOpen::UnderWay => return Some(Accepted::Idle),
                PortOpen::Refused(why) => {
                    listening.state = PortState::Refused;
                    listening.on = None;
                    listening.sleep(false);
                    return Some(Accepted::Refused(listening.row, why));
                }
            },
            PortState::Refused | PortState::Again(_) => return Some(Accepted::Idle),
        }
        if self.ports_held {
            return Some(Accepted::Idle);
        }
        // A port a wait names is asked only once a wait found it ready: under a stream of input
        // a step a batch would otherwise ask the stack for a connection that is not there. One
        // asleep is asked once a wait gathered after its wake finds it awake.
        if (listening.on.is_some() && !listening.ready) || listening.asleep() {
            return Some(Accepted::Idle);
        }
        let accepted = listening.listener.accept();
        // An accept that set work of the port's own under way (a handshake) leaves no wait the
        // port named to find it: it is asked at every step from this one on, not once a wait
        // gathered anew reads it, which a read on its kept set would not gather. A port whose
        // accept starts no work is not asked again (`LinkListener::accept_may_start_work`).
        if listening.listener.accept_may_start_work()
            && listening.on.is_some()
            && !listening.listener.asked_when_ready()
        {
            listening.on = None;
            self.moves = self.moves.wrapping_add(1);
        }
        Some(match accepted {
            Ok(Some(opened)) => Accepted::Link(
                opened,
                listening.endpoint.map(DialEndpoint::Port),
                listening.row,
            ),
            Ok(None) => {
                listening.ready = false;
                Accepted::Idle
            }
            // The connection still waits on the port, which the next step asks again.
            Err(LinkOpenError::Exhausted) => Accepted::Idle,
            Err(_) => {
                self.listeners.remove(at);
                Accepted::Broken
            }
        })
    }

    /// Give the face at `at` the link `link`, in place of the one it holds, which is let go of
    /// with the dial its place's row held. A dial is given with [`Self::put_dial`].
    pub fn put_link<P: FacePlaces<F, N, Dial = L::Dial>>(
        &mut self,
        faces: &mut P,
        at: usize,
        link: Link<F::Placed, L::Dial>,
    ) {
        if let Some(row) = self.relink(faces, at, link) {
            Dial::let_go_in(row);
        }
    }

    /// Give the face at `at` the dial `dial`, under way, in place of the link it holds, which is
    /// let go of: the dial is written into the face's place's row of the dials, where its link
    /// says it lies. A dial for a face past the table is let go of.
    pub fn put_dial<P: FacePlaces<F, N, Dial = L::Dial>>(
        &mut self,
        faces: &mut P,
        at: usize,
        dial: Dial<L::Dial>,
    ) {
        if let Some(row) = self.relink(faces, at, Link::Dialing(DialRow(core::marker::PhantomData)))
        {
            *row = Some(dial);
        }
    }

    /// Give the face at `at` `link`, in place of the one it held, which is let go of: the
    /// place's row of the dials, for the caller to write; `None` past the table.
    // Always inlined: it has few callers, each writing a link it knows (no link, often), and out
    // of line its body is larger than the calls would save. The dial is written by the caller,
    // from its own frame, so it is moved through no call.
    #[inline(always)]
    fn relink<'a, P: FacePlaces<F, N, Dial = L::Dial>>(
        &mut self,
        faces: &'a mut P,
        at: usize,
        link: Link<F::Placed, L::Dial>,
    ) -> Option<&'a mut DialPlace<L::Dial>> {
        self.regenerated();
        self.moved();
        let PlaceMut {
            face, dials: row, ..
        } = faces.place_mut(at)?;
        #[cfg(feature = "resource-snapshot")]
        if let Some(gone) = counted(face.link()) {
            self.receive_ledger.retire(&gone);
        }
        *face.link_mut() = link;
        Some(row)
    }

    /// The dial under way of the face at `at`, in its place's row of the dials: `None` for a
    /// face that holds no dial and for one past the table.
    pub fn face_dial<'a, P: FacePlaces<F, N, Dial = L::Dial>>(
        &self,
        faces: &'a P,
        at: usize,
    ) -> Option<&'a Dial<L::Dial>> {
        faces.place(at)?.dials.as_ref()
    }

    /// Whether the dial under way of the face at `at` is answered between the session's steps
    /// ([`PendingDial::answered_between_steps`]), so its face's life is looked at by the next
    /// step rather than at the pace of a dial under way: `false` for a face that holds no dial
    /// and for one past the table.
    pub fn dial_answered_between_steps<P: FacePlaces<F, N, Dial = L::Dial>>(
        &self,
        faces: &P,
        at: usize,
    ) -> bool {
        self.face_dial(faces, at)
            .is_some_and(|dial| dial.pending.answered_between_steps())
    }

    /// Let go of the dial of the face at `at`, which is over: the endpoint it dialled, the
    /// session's own in `row`, the row the face's life dialled it to, unless the dial names one
    /// apart, which the refusal names. `None` for a face that held no dial, whose link is left as
    /// it is, and for one past the table. Out of line: a dial that answered and one that failed
    /// are each ended here.
    #[inline(never)]
    pub fn end_dial<P: FacePlaces<F, N, Dial = L::Dial>>(
        &mut self,
        faces: &mut P,
        at: usize,
        row: usize,
    ) -> Option<DialEndpoint> {
        self.moved();
        let PlaceMut { face, dials, .. } = faces.place_mut(at)?;
        if !face.link_mut().end_dialing() {
            return None;
        }
        Dial::end_in(dials, row)
    }

    /// Ask the dial `begun` of one of the session's endpoints for the face at `at` once, the
    /// endpoint the session dials in `row` of `texts`, the row the face's life dials. A dial the
    /// network has not answered yet is put in the face's row of the dials ([`Self::put_dial`]), and
    /// `None` is handed back; one answered at once is let go of, before its link is opened, and
    /// its answer is handed back, the face keeping what it held. A dial for a face past the table
    /// is let go of. The time the dial is given up at is its face's life's, read once the ask
    /// returned, so a host whose ask blocks (a refused loopback connect on Windows) does not spend
    /// the dial's time on it.
    pub fn ask_dial<P: FacePlaces<F, N, Dial = L::Dial>, Q: Storage>(
        &mut self,
        faces: &mut P,
        at: usize,
        begun: Begun<L::Dial>,
        row: usize,
        texts: &EndpointTexts<Q>,
    ) -> DialAnswer<L::Pump, N> {
        // A dial that answered has handed out all it held (the socket, the link's buffers, the
        // program's link), and keeps only handles that own nothing, so it is let go of here with
        // nothing to observe: every stack's dial takes those out as it answers. One refused at
        // once has passed to its host's next address already, which is the dial put in the face.
        let mut dial = Dial::begun(begun);
        if let Some(answer) = dial.answer_on::<N, L, Q>(&self.links, row, texts) {
            return Some(answer);
        }
        // Written into the face's place's row from the dial this frame holds, and not handed back
        // through the transport and the session's dial, each of which would move it once more.
        self.put_dial(faces, at, dial);
        None
    }

    /// Ask the dial under way in the face at `at` once over these links ([`Dial::answer_on`]),
    /// where it lies: with `dial-in-flight`, a refused address passes it to its host's next. Once the network answered,
    /// the dial is let go of, the face holds no link, and the answer is handed back with the
    /// endpoint it dialled, named by the row the face's life dials unless the dial names one
    /// apart. `None` while the network has not answered, and for a face that holds no dial or
    /// lies past the table. `texts` are the session's endpoints, which a refused address's next is
    /// begun as an address of ([`Dial::answer_on`]).
    pub fn answer_face_dial<P: FacePlaces<F, N, Dial = L::Dial>, Q: Storage>(
        &mut self,
        faces: &mut P,
        at: usize,
        texts: &EndpointTexts<Q>,
    ) -> Option<FaceDialAnswer<L::Pump, N>> {
        self.moved();
        // The faces apart from the links, so that a refused address can begin its host's next on
        // the links while its face is held.
        let links = &self.links;
        let PlaceMut {
            face, row, dials, ..
        } = faces.place_mut(at)?;
        // Read before the dial is asked: a face whose row is not there leaves its answer unasked.
        let endpoint_row = face.life(row)?.endpoint_row();
        // A place's row holds a dial only while its face's link is that dial (`Self::put_dial`).
        let dial = dials.as_mut()?;
        let answer = dial.answer_on::<N, L, Q>(links, endpoint_row, texts)?;
        // Taken from the dial in hand, not looked up in the row again: a second look would keep
        // a path, never taken, that lets go of the answer.
        let endpoint = dial.take_endpoint(endpoint_row);
        Dial::let_go_in(dials);
        face.link_mut().end_dialing();
        Some((answer, endpoint))
    }

    /// The face at `at`, whose handshake completed, holds its link up: the link it holds is the
    /// one its handshake ran over, and is now one the session's sends go through, a change of the
    /// faces' links ([`Self::generation`]). A face past the table changes nothing.
    pub fn establish<P: FacePlaces<F, N>>(&mut self, faces: &P, at: usize) {
        if faces.face(at).is_some() {
            self.regenerated();
        }
    }

    /// Whether a face other than `id` holds the node `zid` or brings a link to it up: its link is
    /// up or in its handshake, and reaches that node, each face's number read off its row in
    /// `rows`.
    pub fn node_is_held<P: FacePlaces<F, N>>(&self, faces: &P, zid: &[u8], id: FaceId) -> bool {
        // Where the session takes faces off a port, the scan the judging of two links asks too.
        #[cfg(feature = "listen")]
        {
            self.link_to_node(faces, zid, id, false, NodeLinks::Any)
                .is_some()
        }
        #[cfg(not(feature = "listen"))]
        {
            faces.placed().any(|(_, place)| {
                place.face.id(place.row) != Some(id)
                    && place
                        .face
                        .link()
                        .wire()
                        .is_some_and(|wire| wire.reaches(zid))
            })
        }
    }

    /// What the face at `at`, numbered `id`, holds: its role, and what its link came to since it
    /// was last read at `now_us`, as the input its life takes. The answer of a dial under way is
    /// asked here; once it answers, the dial is let go of, its answer written to `answer` and the
    /// endpoint it dialled to `dialled`, kept there for the link it made. A handshake that
    /// completed is read as established even when its link ended after. A face past the table
    /// reads as one taken besides the dial role's whose link moved nothing. The role is the
    /// place's: the first is the dial role's, placed by [`Self::new`] and never dropped
    /// ([`Self::drop_face`]). A table of the dial role's face alone reads every place in that role,
    /// and holds no other face to hold a node. `texts` are the session's endpoints, as
    /// [`Self::answer_face_dial`] reads them.
    // Out of line, so its caller reads the role as a value and takes one path for either role.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub fn read_face<P: FacePlaces<F, N, Dial = L::Dial>, Q: Storage>(
        &mut self,
        faces: &mut P,
        at: usize,
        id: FaceId,
        now_us: u64,
        answer: &mut DialAnswer<L::Pump, N>,
        dialled: &mut Option<DialEndpoint>,
        texts: &EndpointTexts<Q>,
    ) -> FaceRead {
        let role = P::role_at(at);
        // The faces apart from the links, so that a refused dial can begin its next address on
        // the links while its face is held.
        self.moved();
        let links = &self.links;
        let Some(PlaceMut {
            face,
            row: face_row,
            told,
            dials: row,
            ..
        }) = faces.place_mut(at)
        else {
            return FaceRead {
                role,
                input: LinkInput::Tick,
            };
        };
        #[cfg(not(feature = "connectivity"))]
        let _ = told;
        let Some(life) = face.life(face_row) else {
            return FaceRead {
                role,
                input: LinkInput::Tick,
            };
        };
        // What the node's reading asks: whether the dial role's face stands by.
        #[cfg(feature = "listen")]
        let phase = life.phase();
        let endpoint_row = life.endpoint_row();
        // A place's row holds a dial only while its face's link is that dial (`Self::put_dial`).
        // The endpoint is taken from the dial in hand, as `Self::answer_face_dial` takes it.
        let asked = row.as_mut().and_then(|dial| {
            let answered = dial.answer_on::<N, L, Q>(links, endpoint_row, texts)?;
            Some((answered, dial.take_endpoint(endpoint_row)))
        });
        if let Some((answered, endpoint)) = asked {
            let input = if answered.is_ok() {
                LinkInput::DialMade
            } else {
                LinkInput::DialRefused
            };
            *answer = Some(answered);
            *dialled = Some(endpoint);
            Dial::let_go_in(row);
            face.link_mut().end_dialing();
            return FaceRead { role, input };
        }
        // The life reads its link off the wire: an establishment only in its handshake, whose end
        // alone can find the node it reached held by another face, and an end at every phase.
        // A face that holds no link reads the departure of the one it lost, which the dial role's
        // face waits for before it dials again where its departures are held for watchers.
        let LinkRead { input, over } = match face.link().wire() {
            Some(wire) => face.life(face_row).map_or(LinkRead::NOTHING, |life| {
                life.read_link(now_us, || wire.established(), || wire.finished())
            }),
            #[cfg(feature = "connectivity")]
            None => LinkRead {
                input: face.read_departure(face_row, told),
                over: false,
            },
            #[cfg(not(feature = "connectivity"))]
            None => LinkRead::NOTHING,
        };
        #[cfg(feature = "listen")]
        let input = self.read_node(faces, at, id, role, phase, LinkRead { input, over });
        #[cfg(not(feature = "listen"))]
        let _ = (id, over);
        FaceRead { role, input }
    }

    /// What the node a face reached makes of what was read of its link (`read`: its input, and
    /// whether its handshake ended without coming up). A session holds one link to each node.
    /// A handshake that comes up at a node another face's link reaches is judged as
    /// `link_admission::judge_second_link_by` judges a second link, the same rule at both ends:
    /// two links that went opposite ways are two nodes that dialled each other at once, and each
    /// end keeps the one the lower zid dialled, in the order of the session's `link-tie-order`.
    /// With the link admission the handshakes are the admission's, which refuses a second link to
    /// a node the session holds and settles two that cross alike at both ends, so a link up is
    /// kept beside any that comes up after it, whichever way each went, and of two that went the
    /// same way the one up first is kept. Without it a crossing link is judged only once both
    /// are up: one that comes up while the other is still in its handshake is kept and ends
    /// nothing, as its peer already holds it, and the other is judged when it comes up or goes
    /// when its peer cuts it, as a node that keeps its first link (zenoh's transport manager,
    /// `io/zenoh-transport/src/unicast/manager.rs` @ `self.init_existing_transport_unicast(`)
    /// cuts a second one; each link that went the same way is a face of its own, as each link
    /// zenoh-pico's peer is dialled over is a peer of its own. The face
    /// whose link the rule refuses is held elsewhere as its handshake ends, and when the rule keeps
    /// the new link the other one is ended, its peer told. A handshake that ended without coming
    /// up at a node another face holds is held elsewhere too, whichever face's it is, and the
    /// face's life answers by its role: the dial role's stands by, and dials again once no other
    /// face holds the node; one taken or added beside it goes with its link, so that a face added
    /// to an endpoint of a node the session holds dials that node no further. A node the dial
    /// role stood by for is free where a link reached it, the dial role's own or one it stood by
    /// for, and unreached where the stand-by began at a handshake cut and every link it stood by
    /// for went without completing its own: the node then answered nothing, and the life walks on
    /// by its retry where a free node is dialled at once (`LinkInput::NodeUnreached`). Only a
    /// table that takes faces besides the dial role's has another face to hold a node.
    #[cfg(feature = "listen")]
    #[allow(clippy::too_many_arguments)]
    fn read_node<P: FacePlaces<F, N>>(
        &mut self,
        faces: &P,
        at: usize,
        id: FaceId,
        role: LinkRole,
        phase: LinkPhase,
        read: LinkRead,
    ) -> LinkInput {
        let LinkRead { input, over } = read;
        if !P::shares_nodes() {
            return input;
        }
        let own = faces.face(at).and_then(|face| face.link().wire());
        let node = own.as_ref().and_then(FaceSession::node);
        if over {
            if let Some(node) = node.filter(|node| self.node_is_held(faces, node.as_slice(), id)) {
                if role == LinkRole::Dial {
                    self.stood_by = Some(node);
                    // The handshake over here reached no node; whether a link it stands by for
                    // did is read off those links.
                    self.unreached = self
                        .link_to_node(faces, node.as_slice(), id, false, NodeLinks::Reached)
                        .is_none();
                }
                return LinkInput::HeldElsewhere;
            }
        }
        if input == LinkInput::Established {
            if let (Some(own), Some(node)) = (own, node) {
                // A handshake completed at the node: a stand-by for it, begun here or held
                // already, is for a node a link reached.
                if self.stood_by == Some(node) {
                    self.unreached = false;
                }
                let own_dialled = own.dialled();
                if let Some((rival_at, dialled)) = self.link_to_node(
                    faces,
                    node.as_slice(),
                    id,
                    own_dialled,
                    NodeLinks::Rival {
                        #[cfg(feature = "transport-multilink")]
                        joins: own.joins(),
                    },
                ) {
                    let tie = self.tie;
                    // A node the session has not been told orders below every zid in either order,
                    // so the order named for it decides nothing.
                    let (local, order) = match &tie {
                        Some((zid, order)) => (zid.as_slice(), *order),
                        None => (&[][..], LinkTieOrder::ZidNumber),
                    };
                    // With the admission, whose books settled every link still in its handshake
                    // alike at both ends, a link up is kept beside one that comes up after it,
                    // whichever way each went. Without it, a link that comes up while the crossing
                    // one is still in its handshake is kept and nothing is ended yet: its peer
                    // holds it up once this end sent or took its OpenAck, and a node that keeps
                    // its first link cuts the crossing one, which would leave the pair none had
                    // this one been ended for it. The zids settle the pair once both are up,
                    // which both ends of a pair that keep both then read alike.
                    let judged = match (self.refuses_second_links(), Self::is_up(faces, rival_at)) {
                        (true, true) => Some(SecondLink::Refuse),
                        (false, false) => None,
                        _ => Some(judge_second_link_by(
                            order,
                            dialled,
                            own_dialled,
                            local,
                            node.as_slice(),
                        )),
                    };
                    match judged {
                        None => {}
                        Some(SecondLink::Refuse) => {
                            if role == LinkRole::Dial {
                                self.stood_by = Some(node);
                                self.unreached = false;
                            }
                            return LinkInput::HeldElsewhere;
                        }
                        // This link is the one kept: the other goes, and the dial role's face, if
                        // it held the other, stands by for the node once its link has ended.
                        Some(SecondLink::Replace) => {
                            if rival_at == 0 {
                                self.stood_by = Some(node);
                                self.unreached = false;
                            }
                            if let Some(wire) =
                                faces.face(rival_at).and_then(|face| face.link().wire())
                            {
                                wire.end();
                            }
                        }
                    }
                }
            }
        }
        if role == LinkRole::Dial
            && phase == LinkPhase::Held
            && !self
                .stood_by
                .is_some_and(|node| self.node_is_held(faces, node.as_slice(), id))
        {
            return if self.unreached {
                LinkInput::NodeUnreached
            } else {
                LinkInput::NodeFree
            };
        }
        input
    }

    /// Whether the face at `at` holds a link its life brought up.
    #[cfg(feature = "listen")]
    fn is_up<P: FacePlaces<F, N>>(faces: &P, at: usize) -> bool {
        faces
            .place(at)
            .and_then(|place| place.face.life(place.row))
            .is_some_and(|life| life.phase() == LinkPhase::Up)
    }

    /// The place of a face other than `id` whose link reaches the node `zid`, up or in its
    /// handshake, and whether this node dialled that link: the first such link of those `asked`
    /// for, a way read against `own_dialled` (whether this node dialled the link being judged).
    /// [`NodeLinks::Any`] asks whether the node is held at all; [`NodeLinks::Rival`] asks for the
    /// link the rule judges that one against (`Self::read_node`): with the link admission, one
    /// that is up, whichever way it went; without it, one that went the other way, up or in its
    /// handshake. Out of line: one scan of the faces for every question about a node.
    #[cfg(feature = "listen")]
    #[inline(never)]
    fn link_to_node<P: FacePlaces<F, N>>(
        &self,
        faces: &P,
        zid: &[u8],
        id: FaceId,
        own_dialled: bool,
        asked: NodeLinks,
    ) -> Option<(usize, bool)> {
        faces.placed().find_map(|(place_at, place)| {
            if place.face.id(place.row) == Some(id) {
                return None;
            }
            let wire = place.face.link().wire()?;
            if !wire.reaches(zid) {
                return None;
            }
            let dialled = wire.dialled();
            // Two links that went opposite ways are two nodes that dialled each other at once. The
            // admission settles every link still in its handshake, either way it went, by both
            // ends' books, so a rival there is not one yet: ending this link for it would end
            // the one each book keeps, leaving the pair none. Without the admission, a crossing
            // link is this rule's to resolve in any phase, and one that went the same way is a
            // face of its own.
            let found = match asked {
                NodeLinks::Any => true,
                NodeLinks::Reached => wire.established(),
                // Two links that ran the multilink extension are links of one session, which the
                // session's join takes or closes, as upstream's transport adds a link to the one
                // it holds to the node.
                #[cfg(feature = "transport-multilink")]
                NodeLinks::Rival { joins: true } if wire.joins() => false,
                NodeLinks::Rival { .. } if self.refuses_second_links() => wire.established(),
                NodeLinks::Rival { .. } => dialled != own_dialled,
            };
            found.then_some((place_at, dialled))
        })
    }

    /// The reading of the node a face's link reached that [`Self::read_face`] makes, for an
    /// owner that reads each face's link itself and tells its life what it read: `input`, read
    /// off the face at `at`, numbered `id`, in `phase`, `over` once its handshake is over. The
    /// dial role's face stands by for a node another face holds and dials again once none does; a
    /// face beside it whose handshake is over at such a node is held elsewhere as well, and goes.
    #[cfg(feature = "listen")]
    #[allow(clippy::too_many_arguments)]
    pub fn read_dial_node<P: FacePlaces<F, N>>(
        &mut self,
        faces: &P,
        at: usize,
        id: FaceId,
        phase: LinkPhase,
        input: LinkInput,
        over: bool,
    ) -> LinkInput {
        let role = P::role_at(at);
        self.read_node(faces, at, id, role, phase, LinkRead { input, over })
    }

    /// The node the link of the face at `at`, numbered `id`, reached, when another face holds
    /// that node or brings a link to it up: what the dial role's face stands by for once its
    /// handshake is over. Read before the link's task is ended.
    pub fn held_node<P: FacePlaces<F, N>>(
        &self,
        faces: &P,
        at: usize,
        id: FaceId,
    ) -> Option<SessionZid> {
        let node = faces.face(at)?.link().wire()?.node()?;
        if !self.node_is_held(faces, node.as_slice(), id) {
            return None;
        }
        Some(node)
    }

    /// Why the handshake of the face at `at` ended: the Close this end staged for it, its task's
    /// end, or its deadline. A face that holds no link ended with it.
    pub fn handshake_end<P: FacePlaces<F, N>>(&self, faces: &P, at: usize) -> HandshakeEnd {
        match faces.face(at).and_then(|face| face.link().wire()) {
            Some(wire) => match (wire.close_reason(), wire.finished()) {
                (Some(reason), _) => HandshakeEnd::Closed(reason),
                (None, true) => HandshakeEnd::Ended,
                (None, false) => HandshakeEnd::NoAnswerInTime,
            },
            None => HandshakeEnd::Ended,
        }
    }

    /// End the task of the link of the face at `at`, if it holds one.
    /// Out of line: a face's poll and the bring-up of a link end a link in three places.
    #[inline(never)]
    pub fn abort_link<P: FacePlaces<F, N>>(&self, faces: &P, at: usize) {
        if let Some(wire) = faces.face(at).and_then(|face| face.link().wire()) {
            wire.abort();
        }
    }

    /// Have every face's link write what it owes its stack, as far as the stack takes it now, so
    /// a link whose stack has room by now gives back the outbound slot its frame held, and its
    /// session offer the batches it keeps behind that frame.
    pub fn write_owed_now<P: FacePlaces<F, N>>(&self, faces: &P) {
        for wire in faces
            .placed()
            .filter_map(|(_, place)| place.face.link().wire())
        {
            wire.write_owed_now();
        }
    }

    /// What a publish that waits for an outbound slot waits on: each face's link that owes its
    /// stack the rest of a frame, for its room and its input. A link whose stack gives no wait is
    /// not in it.
    pub fn owing_waits<P: FacePlaces<F, N>>(&self, faces: &P) -> OwingWaits {
        let mut waits = OwingWaits::new_static();
        let owing = faces
            .placed()
            .filter_map(|(_, place)| place.face.link().wire())
            .filter(|wire| wire.owes_write())
            .filter_map(|wire| wire.input_wait());
        for on in owing {
            // A link keeps the rest it owes in its own slot, so more may owe than the room holds:
            // the wait is for the first, and the write after it looks at every link.
            if waits.push(LinkWait::input_or_room(on)).is_err() {
                break;
            }
        }
        waits
    }

    /// What a read waits for, for at most `most_us` microseconds of the session's clock, the
    /// unit every bound it is read off is in: the input of every link that
    /// holds none already and gives a wait, a connection on every port that gives one, and
    /// `others` after them; no wait at all when a link holds input. A link that owes its stack the
    /// rest of a frame is waited on for room as well. A link that waits in its own loop, or a port
    /// that gives no wait, bounds the wait at a look; a face bounds it at the time its link stands
    /// to be looked at again ([`UnicastLink::wake_at`]): a dial under way or waiting at its
    /// next look, a handshake at its deadline. `beside`, a wake of the stack's (the program's word
    /// that the session's clock moved on), ends whatever wait the links make, a sleep to the next
    /// dial among them; it makes no wait where they make none. `now_us` reads the clock, which
    /// only a face with such a time asks, once. Bounded at nothing, the wait is a look of no time
    /// at the same entries, made all the same: what it finds ready is told to the links and ports
    /// as any wait's is ([`Self::seen`]). The wait is gathered in `room`, the reader's buffer,
    /// which a wait on entries keeps until the reader puts it back ([`WaitRoom::put_back`]); one
    /// on none leaves it there. A face of `faces` whose row is lent is passed over: its input, what
    /// its link holds and its time are the step's that holds it.
    #[allow(clippy::too_many_arguments)]
    pub fn idle_wait<P: FacePlaces<F, N>, R: RowsLent>(
        &mut self,
        room: &mut WaitRoom,
        faces: WaitedFaces<'_, P, R>,
        most_us: u64,
        now_us: &mut dyn FnMut() -> u64,
        others: impl IntoIterator<Item = LinkWait>,
        beside: Option<LinkWait>,
    ) -> IdleWait {
        // The room is the one reader's, which puts each wait gathered in it back before it
        // gathers the next: a buffer out here is a wait a read never put back, and the read looks
        // again after a tick rather than gather into a buffer of the heap.
        let Some(mut waits) = room.waits.take() else {
            debug_assert!(false, "a wait gathered in the room was not put back");
            return if most_us > 0 {
                IdleWait::Sleep(most_us.min(LOOK_US))
            } else {
                IdleWait::None
            };
        };
        debug_assert!(waits.is_empty(), "the room's buffer came back emptied");
        let mut holds = false;
        // A wait past the room the open reserved is not made: the read looks again at once rather
        // than grow the buffer after the open.
        let mut look_again = false;
        let mut own_loop = false;
        let mut dial_left_us: Option<u64> = None;
        let mut now = None;
        let mut read_now = || *now.get_or_insert_with(&mut *now_us);
        let WaitedFaces { table, lent } = faces;
        for (at, place) in table.placed() {
            if lent.holds(at) {
                continue;
            }
            let face = place.face;
            // The soonest a face's link is to be looked at again bounds the wait.
            let wake = face.life(place.row).and_then(|life| match life.phase() {
                LinkPhase::Up | LinkPhase::Idle | LinkPhase::Held | LinkPhase::Closed => None,
                _ => life.wake_at(read_now()),
            });
            if let Some(wake_us) = wake {
                let left_us = wake_us.saturating_sub(read_now());
                dial_left_us = Some(dial_left_us.map_or(left_us, |held| held.min(left_us)));
            }
            // A face waiting, dialling or standing by brings no input of its own: its time, read
            // above, is what wakes the read for it.
            if let Some(wire) = face.link().wire() {
                match wire.look() {
                    WireLook::HoldsInput => holds = true,
                    // Its input waits in the stack until another link gives a receive buffer
                    // back, which that link's own input wakes the read for.
                    WireLook::WaitsForBuffer => {}
                    // A link that owes its stack a write, or its reader answers it had no room
                    // for, is waited on for its room as well as its input: its read goes on, so
                    // its peer's stream drains and the peer finds room for what it owes in turn.
                    look => match wire.input_wait() {
                        Some(on) => {
                            // A link whose stack has a timer of its own is stepped when it falls
                            // due, whatever its input. One due now is read as a link that holds
                            // input: a call over another user of the same socket (its listener, a
                            // keep-alive's write) may have taken its input off the port into the
                            // stack, where no wait on the port finds it, so a look of no time on
                            // the port would leave it unread. quinn, at the version upstream's
                            // lock pins (0.11.12), wakes a blocked reader so, on the stream's
                            // `Readable` event whichever task drove the connection
                            // (`src/connection.rs`, `wake_stream(id, &mut self.blocked_readers)`).
                            #[cfg(all(feature = "quic", not(feature = "session-slot")))]
                            if let Some(left_ms) = wire.step_due_ms() {
                                holds |= left_ms == 0;
                                let left_us = left_ms.saturating_mul(1_000);
                                dial_left_us =
                                    Some(dial_left_us.map_or(left_us, |held| held.min(left_us)));
                            }
                            // A link whose reader stopped reading it is woken by its room alone:
                            // the input it holds stays unread until the room lets the reader
                            // send what it owes, and a wait on that input would end at once.
                            let wait = match look {
                                WireLook::StoppedForRoom => LinkWait::room(on),
                                WireLook::OwesWrite | WireLook::WaitsForRoom => {
                                    LinkWait::input_or_room(on)
                                }
                                _ => LinkWait::input(on),
                            };
                            look_again |= !put_wait(&mut waits, wait);
                        }
                        None => own_loop = true,
                    },
                }
            }
        }
        if holds {
            waits.clear();
            room.waits = Some(waits);
            return IdleWait::None;
        }
        // Asked at each wait: a listener whose own work is under way (a WebSocket handshake) or
        // that takes no connection now gives no wait on its port until that changes. Held ports
        // give none either, nor a look again: what waits on them is taken once they are let go.
        // A port asked when ready that gives no wait sleeps where the session's wake is waited on
        // beside the links and the port was given it: its own work wakes the read.
        #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
        let wakes_ports = self.port_waker.is_some() && beside.is_some();
        #[cfg(feature = "listen")]
        let mut asleep = false;
        #[cfg(feature = "listen")]
        for listening in self.listeners.iter_mut() {
            // A port refused gives nothing to wait on: its time to be listened on again is the
            // session's due.
            if matches!(listening.state, PortState::Refused | PortState::Again(_)) {
                continue;
            }
            // A held port that listens gives no wait either; one whose open is under way is
            // still waited on, as its open takes no connection.
            if self.ports_held && matches!(listening.state, PortState::Listening) {
                continue;
            }
            // A port whose stack has a timer of its own is asked when it falls due, whatever its
            // input.
            #[cfg(all(feature = "quic", not(feature = "session-slot")))]
            if let Some(left_ms) = listening.listener.step_due_ms() {
                let left_us = left_ms.saturating_mul(1_000);
                dial_left_us = Some(dial_left_us.map_or(left_us, |held| held.min(left_us)));
            }
            let on = listening.listener.input_wait();
            let was = listening.on;
            // A port that names no wait is asked how it stands only where it may sleep.
            #[cfg(any(feature = "quic", feature = "serial"))]
            let woke = {
                let was_asleep = listening.asleep();
                let asked = (on.is_some() || wakes_ports) && listening.listener.asked_when_ready();
                listening.on = on.filter(|_| asked);
                listening.sleep(on.is_none() && asked && wakes_ports);
                was_asleep && !listening.asleep()
            };
            // A build with no port that sleeps asks a port only where it names a wait.
            #[cfg(not(any(feature = "quic", feature = "serial")))]
            let woke = {
                listening.on = on.filter(|_| listening.listener.asked_when_ready());
                false
            };
            if (listening.on.is_none() && was.is_some()) || woke {
                self.moves = self.moves.wrapping_add(1);
            }
            // A port whose own work waits for room on what it names is waited on for that too.
            #[cfg(feature = "secure-stream")]
            let room = listening.listener.waits_for_room();
            #[cfg(not(feature = "secure-stream"))]
            let room = false;
            match on {
                Some(on) => {
                    let wait = if room {
                        LinkWait::input_or_room(on)
                    } else {
                        LinkWait::input(on)
                    };
                    if !put_wait(&mut waits, wait) {
                        // No wait can find a port ready that the read has no room to wait on:
                        // it is asked at every look until a read has room for it.
                        if listening.on.take().is_some() {
                            self.moves = self.moves.wrapping_add(1);
                        }
                        look_again = true;
                    }
                }
                None if listening.asleep() => asleep = true,
                None => look_again = true,
            }
        }
        for other in others {
            look_again |= !put_wait(&mut waits, other);
        }
        let most = dial_left_us.map_or(most_us, |left| left.min(most_us));
        // A sleeping port's wake, waited on beside the links, ends the wait for it.
        #[cfg(feature = "listen")]
        let port_sleeps = asleep;
        #[cfg(not(feature = "listen"))]
        let port_sleeps = false;
        let us = match (waits.is_empty(), look_again) {
            // A port that gives no wait is looked at again after a bounded sleep.
            (true, true) if most > 0 => Some(most.min(LOOK_US)),
            (true, _) => match dial_left_us {
                Some(_) if most > 0 => Some(most),
                _ if port_sleeps && most > 0 => Some(most),
                _ => None,
            },
            (false, _) if most > 0 => Some(if own_loop || look_again {
                most.min(LOOK_US)
            } else {
                most
            }),
            // Bounded at nothing, a look of no time: a step that reads only what a wait found ready
            // reads the links and ports it finds so.
            (false, _) => Some(0),
        };
        // A sleep a wake beside it ends is a wait on the wake.
        if let (Some(_), Some(wake)) = (us, beside) {
            // Refused, the wait still ends at its bound, which is no longer than the sleep.
            put_wait(&mut waits, wake);
        }
        match us {
            Some(us) if !waits.is_empty() => IdleWait::on(waits, us),
            // A wait that takes no buffer leaves it in the room.
            us => {
                waits.clear();
                room.waits = Some(waits);
                us.map_or(IdleWait::None, IdleWait::Sleep)
            }
        }
    }

    /// Tell what `wait` found ([`IdleWait::found`]), the buffer left with it: mark each port it
    /// found ready, and tell each link its owner waits on whether it found input in its stack
    /// (`FaceSession::input_seen`, with `listen` or `group`): what the reader tells under the
    /// session's lock after each wait it gathered, before it puts the buffer back
    /// ([`WaitRoom::put_back`]); telling it again tells the same. Out of line: the open's steps and
    /// each read tell their wait.
    #[inline(never)]
    pub fn seen<P: FacePlaces<F, N>>(&mut self, faces: &P, wait: &IdleWait) {
        // A read that made no wait on its links (none to wait on, a sleep) found nothing of them
        // and tells them nothing: what a link was last told stands.
        #[cfg(any(feature = "listen", feature = "group"))]
        if !matches!(wait, IdleWait::Input { .. }) {
            return;
        }
        #[cfg(any(feature = "listen", feature = "group"))]
        let found = wait.found();
        // A link the wait did not look at (one that held input, or waited for a buffer) is told it
        // found nothing all the same: what it holds is read whatever it is told, and the next wait
        // or move reads its stack.
        #[cfg(any(feature = "listen", feature = "group"))]
        for wire in faces
            .placed()
            .filter_map(|(_, place)| place.face.link().wire())
        {
            if let Some(port) = wire.input_wait() {
                wire.input_seen(found.iter().any(|ready| ready.on == port));
            }
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let _ = faces;
        #[cfg(feature = "listen")]
        for listening in self.listeners.iter_mut() {
            if listening
                .on
                .is_some_and(|port| found.iter().any(|ready| ready.on == port))
            {
                listening.ready = true;
                self.moves = self.moves.wrapping_add(1);
            }
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let _ = wait;
    }

    /// The session's links moved: each link its owner waits on reads its stack at its next step,
    /// whatever a wait found there before. A run of steps that makes no wait (a group's burst,
    /// what a link took in one receive) passes over a stack that gave nothing until the move
    /// that ends it, so no link waits longer than a move for its input to be read.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub fn links_moved<P: FacePlaces<F, N>>(&self, faces: &P) {
        for wire in faces
            .placed()
            .filter_map(|(_, place)| place.face.link().wire())
        {
            if wire.input_wait().is_some() {
                wire.input_seen(true);
            }
        }
    }

    /// Let go of every dial under way, whose connection is then not made, and of every port.
    pub fn end_dials_and_ports<P: FacePlaces<F, N, Dial = L::Dial>>(&mut self, faces: &mut P) {
        self.moved();
        for (_, place) in faces.placed_mut() {
            if place.face.link_mut().end_dialing() {
                Dial::let_go_in(place.dials);
            }
        }
        #[cfg(feature = "listen")]
        self.listeners.clear();
        #[cfg(feature = "listen-in-background")]
        self.unbound.clear();
    }

    /// End the session's links: every port it listens on is let go of first, as zenoh's close
    /// deletes each listener before it closes its transports
    /// (`io/zenoh-transport/src/unicast/manager.rs` @ `let _ = pl.del_listener(ep).await;`), so
    /// a closed session is reached at none whatever still holds it; then every face's link,
    /// whatever it is doing, after `each` is shown the face, telling an established peer so where
    /// `tells_peers` says: a session whose original closes with nothing said leaves its peers to
    /// read the end of the link. Every peer is told before any link is waited for, as zenoh's
    /// close pushes its Close on every link before it deletes the transport
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `p.push_transport_message(msg, Priority::Background);`), and the links are drained side by
    /// side (`Self::drain_closes`), so the end waits for its slowest link and not for the sum of
    /// them. A table of one face has no link beside its own to drain: its link's own end tells
    /// its peer and drains the close on the link's stream ([`FaceSession::end`]), the one path a
    /// close takes there. Each face's life is closed, which lets go of what it held; the dial
    /// role's face stays, with no link and no redial; the others go.
    pub fn end_faces<P: FacePlaces<F, N, Dial = L::Dial>, W: LinkWaits>(
        &mut self,
        faces: &mut P,
        tells_peers: bool,
        drain: CloseDrain<'_, W>,
        mut each: impl FnMut(&mut F),
    ) {
        self.regenerated();
        self.moved();
        #[cfg(feature = "listen")]
        self.listeners.clear();
        #[cfg(feature = "listen-in-background")]
        self.unbound.clear();
        for (_, place) in faces.placed_mut() {
            let PlaceMut {
                face,
                row: face_row,
                ..
            } = place;
            each(face);
            // A close asks to let go of the dial or the link, which is what follows here for
            // every face alike, so its effects are not read; it reads no time.
            if let Some(life) = face.life_mut(face_row) {
                let _ = life.input(LinkInput::Close, 0);
            }
            if P::closes_side_by_side(tells_peers) {
                if let Some(wire) = face.link().wire() {
                    wire.tell_close();
                }
            }
        }
        if P::closes_side_by_side(tells_peers) {
            Self::drain_closes(faces, drain);
        }
        for (_, place) in faces.placed_mut() {
            let PlaceMut {
                face, dials: row, ..
            } = place;
            if let Some(wire) = face.link().wire() {
                // A link the drain ended is told nothing again, and its end waits for nothing.
                if tells_peers {
                    wire.close();
                }
                wire.abort();
            }
            let link = core::mem::replace(face.link_mut(), Link::Idle);
            match link {
                Link::Placed(placed) => {
                    #[cfg(feature = "resource-snapshot")]
                    self.receive_ledger.retire(&placed.message_reading());
                    #[cfg(not(feature = "resource-snapshot"))]
                    let _ = placed;
                }
                Link::Dialing(_) => Dial::let_go_in(row),
                Link::Idle => {}
            }
        }
        faces.keep_dial_only();
    }

    /// Drain the closes of the links of `faces` told they end (`FaceWire::tell_close`), side by
    /// side: each turn writes what every link owes as far as its stack takes it now
    /// (`FaceWire::close_turn`), and the wait between turns ends on room on any of them or at
    /// the first link's due, so each link is held to its own close's wait and the whole drain to
    /// its slowest link's. The wait is for room alone: what a peer still sends is read by nothing
    /// any more, and would end every wait at once. A link whose stack names no wait for its room
    /// bounds the wait at a look, a sleep where no link names one, as does a link whose place
    /// another thread holds, looked at again while any other link owes; a drain left with held
    /// links alone ends, since a holder may be waiting for the session this end holds, and each
    /// such link is closed whole by its holder as it lets go (`FaceSite::close_or_next`). A
    /// link whose stack runs timers of its own (QUIC's) bounds the wait by the next of them,
    /// which its next turn runs.
    fn drain_closes<P: FacePlaces<F, N>, W: LinkWaits>(faces: &P, drain: CloseDrain<'_, W>) {
        let CloseDrain {
            waits,
            now_us,
            sleep_us,
        } = drain;
        loop {
            let now = now_us();
            let mut on = OwingWaits::new_static();
            let mut first_due = None::<u64>;
            let mut look = false;
            #[cfg(all(feature = "quic", not(feature = "session-slot")))]
            let mut step_us = None::<u64>;
            for wire in faces
                .placed()
                .filter_map(|(_, place)| place.face.link().wire())
            {
                match wire.close_turn(now) {
                    CloseTurn::Owes { due_us } => {
                        first_due = Some(first_due.map_or(due_us, |first: u64| first.min(due_us)));
                        match wire.room_wait() {
                            Some(room) if on.push(LinkWait::room(room)).is_ok() => {}
                            _ => look = true,
                        }
                        #[cfg(all(feature = "quic", not(feature = "session-slot")))]
                        if let Some(ms) = wire.step_due_ms() {
                            let us = ms.saturating_mul(1_000);
                            step_us = Some(step_us.map_or(us, |first: u64| first.min(us)));
                        }
                    }
                    CloseTurn::Held => look = true,
                    CloseTurn::Ended => {}
                }
            }
            let Some(due) = first_due else {
                return;
            };
            let left_us = due.saturating_sub(now);
            #[cfg(all(feature = "quic", not(feature = "session-slot")))]
            let left_us = step_us.map_or(left_us, |us| left_us.min(us));
            let bound = if look {
                left_us.min(DIAL_LOOK_MS.saturating_mul(1_000))
            } else {
                left_us
            };
            if on.is_empty() {
                sleep_us(bound);
            } else {
                waits.wait(&on, bound);
            }
        }
    }
}

/// What the end of a session drains its links' closes with (`LinkSupervisor::end_faces`): the
/// waits of its stack, its clock in microseconds, and a sleep in microseconds for a wait on links
/// none of which names a handle.
pub struct CloseDrain<'a, W> {
    /// The waits of the session's stack.
    pub waits: &'a W,
    /// The session's clock, in microseconds.
    pub now_us: &'a mut dyn FnMut() -> u64,
    /// A sleep of the given microseconds.
    pub sleep_us: &'a mut dyn FnMut(u64),
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::rc::Rc;
    use alloc::vec;
    use core::cell::Cell;
    use core::sync::atomic::Ordering;

    use crate::ip_stack::OwnedHeapLink;
    use crate::link_cells::{CellOwner, CellRc, CellRef};
    use crate::session_drive::{DynLink, LinkListener, Locator};
    use crate::{ClockSource, CoopLocalSet, CoopRuntime};
    #[cfg(feature = "listen")]
    use wz_session_core::policy::SessionPolicy;

    struct Still;

    impl ClockSource for Still {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// A session's half of a link: whether it is established, the node it reached, how often it
    /// was ended, and what it was last told of its stack.
    struct Session {
        established: bool,
        node: Option<SessionZid>,
        /// Whether this node dialled the link.
        #[cfg(feature = "listen")]
        dialled: bool,
        /// Whether the link ran the multilink extension with its node.
        #[cfg(all(feature = "listen", feature = "transport-multilink"))]
        joins: bool,
        ended: Rc<Cell<u32>>,
        /// How often the link was told it ends.
        told: Rc<Cell<u32>>,
        closed: Option<CloseReason>,
        #[cfg(any(feature = "listen", feature = "group"))]
        seen: Rc<Cell<Option<bool>>>,
        /// How many transport messages the link's receive path has counted.
        #[cfg(feature = "resource-snapshot")]
        messages: Rc<Cell<u64>>,
    }

    impl FaceSession for Session {
        fn established(&self) -> bool {
            self.established
        }

        fn node(&self) -> Option<SessionZid> {
            self.node
        }

        #[cfg(feature = "listen")]
        fn dialled(&self) -> bool {
            self.dialled
        }

        #[cfg(all(feature = "listen", feature = "transport-multilink"))]
        fn joins(&self) -> bool {
            self.joins
        }

        fn end(&self) {
            self.ended.set(self.ended.get() + 1);
        }

        fn tell_end(&self) {
            self.told.set(self.told.get() + 1);
        }

        fn close_reason(&self) -> Option<CloseReason> {
            self.closed
        }

        #[cfg(any(feature = "listen", feature = "group"))]
        fn input_seen(&self, ready: bool) {
            self.seen.set(Some(ready));
        }

        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            BuildMessageReading {
                messages: self.messages.get(),
                ..BuildMessageReading::empty()
            }
        }
    }

    type TestLink = Link<TestWire, Answer>;

    /// What a place of these tests' face tables holds: the face's record, no row and no told mark
    /// beside it, as the tests' faces keep their own number and life.
    type TestPlace<F, D> =
        CoreFacePlace<<F as FaceRecord>::Row, <F as FaceRecord>::Told, TablePlace<F, D>>;

    /// The face table of these tests: the session core's, its places in memory the test leaks.
    type TestTable<F, D, const NP: usize = 8> =
        FaceTable<TestPlace<F, D>, face_table::Strided<TestPlace<F, D>>, NP>;

    /// The faces a test table holds beside one of its places.
    type TestBeside<'a, F, D, const NP: usize> = <TestTable<F, D, NP> as FacePlaces<F>>::Beside<'a>;

    /// A table of `places` places, the session holding each, the dial role's at the first holding
    /// `dial` and every other free of a face.
    fn table<F: FaceRecord<Row = (), Told = ()>, D: 'static, const NP: usize>(
        dial: F,
        places: usize,
    ) -> TestTable<F, D, NP> {
        let leaked: &'static mut [MaybeUninit<TestPlace<F, D>>] =
            Vec::leak((0..places).map(|_| MaybeUninit::uninit()).collect());
        // SAFETY: the places are a leaked array, each aligned for a place and a place's size apart,
        // reached by the table alone and never given back.
        let store: face_table::Strided<TestPlace<F, D>> = unsafe {
            face_table::Strided::over(
                core::ptr::NonNull::from(leaked).cast::<u8>(),
                core::mem::size_of::<TestPlace<F, D>>(),
                places,
            )
        };
        let mut table = FaceTable::over(store);
        let mut dial = Some(dial);
        for at in 0..places {
            let kind = if at == 0 {
                face_table::FaceKind::Dial
            } else {
                face_table::FaceKind::Taken
            };
            let face = if at == 0 { dial.take() } else { None };
            // SAFETY: the maker writes the place whole: its row, its told mark and its record.
            let made = unsafe {
                table.take(at, kind, |place, _| {
                    let place = place.as_mut_ptr();
                    core::ptr::addr_of_mut!((*place).row).write(());
                    core::ptr::addr_of_mut!((*place).told).write(());
                    core::ptr::addr_of_mut!((*place).up).write(FaceUp::default());
                    let record = core::ptr::addr_of_mut!((*place).record);
                    match face {
                        Some(face) => TablePlace::write_holding(record, |at| {
                            at.write(face);
                        }),
                        None => record.write(TablePlace::free()),
                    }
                })
            };
            assert!(made.is_some(), "the table has the place");
        }
        table
    }

    /// The faces of these tests over the network `L`: the supervisor and the table it is handed,
    /// each method the supervisor's own over that table, so a test reads as it would of a
    /// supervisor that held its faces.
    struct Supervised<L: SessionLinks, F: FaceRecord = TestFace, const NP: usize = 8> {
        links: LinkSupervisor<L, F>,
        /// The reader's buffer of waits, which each wait is gathered in.
        room: WaitRoom,
        table: TestTable<F, L::Dial, NP>,
        /// The session's endpoints, none written: a dial these tests ask reaches an endpoint of
        /// no text.
        texts: EndpointTexts<OnUse>,
    }

    impl<L, F, const NP: usize> Supervised<L, F, NP>
    where
        L: SessionLinks,
        F: FaceRecord<Pump = L::Pump, Dial = L::Dial, Row = (), Told = ()>,
    {
        /// The faces, each link's wire read off its record.
        fn new(links: L, dial: F, places: usize, waits: usize) -> Option<Self> {
            Some(Self {
                links: LinkSupervisor::new(links),
                room: WaitRoom::reserved(waits)?,
                table: table(dial, places),
                texts: EndpointTexts::counted(0, 0),
            })
        }

        fn places(&self) -> usize {
            FacePlaces::places(&self.table)
        }

        fn takes_faces(&self) -> bool {
            <TestTable<F, L::Dial, NP> as FacePlaces<F>>::TAKES
        }

        fn face(&self, at: usize) -> Option<&F> {
            FacePlaces::face(&self.table, at)
        }

        fn face_mut(&mut self, at: usize) -> Option<&mut F> {
            self.links.face_mut(&mut self.table, at)
        }

        fn faces(&self) -> impl Iterator<Item = &F> {
            self.table.placed().map(|(_, place)| place.face)
        }

        fn faces_mut(&mut self) -> impl Iterator<Item = &mut F> {
            self.links
                .faces_mut(&mut self.table)
                .map(|(_, place)| place.face)
        }

        fn placed(&self) -> impl Iterator<Item = (usize, &F)> {
            self.table.placed().map(|(at, place)| (at, place.face))
        }

        fn record_mut(&mut self, at: usize) -> Option<&mut F> {
            FacePlaces::face_mut(&mut self.table, at)
        }

        fn split_record(&mut self, at: usize) -> Option<(&mut F, TestBeside<'_, F, L::Dial, NP>)> {
            FacePlaces::split_face(&mut self.table, at)
        }

        fn records_mut(&mut self) -> impl Iterator<Item = (usize, &mut F)> {
            FacePlaces::placed_mut(&mut self.table).map(|(at, place)| (at, place.face))
        }

        fn free_place(&self) -> Option<usize> {
            (1..self.places()).find(|at| self.face(*at).is_none())
        }

        fn held(&self) -> usize {
            self.faces().count()
        }

        fn moves(&self) -> u32 {
            self.links.moves()
        }

        fn generation(&self) -> u64 {
            self.links.generation()
        }

        fn ports_to_ask(&self) -> bool {
            self.links.ports_to_ask()
        }

        fn listens(&self) -> bool {
            self.links.listens()
        }

        #[cfg(feature = "listen")]
        fn listen(&mut self, at: Locator, endpoint: Option<usize>) -> Result<(), LinkOpenError> {
            self.links.listen(at, "", 0, endpoint)
        }

        #[cfg(feature = "listen")]
        fn accept_at(&mut self, at: usize) -> Option<Accepted<L::Pump>> {
            self.links.accept_at(at)
        }

        fn next_face_id(&self) -> FaceId {
            self.links.next_face_id()
        }

        fn advance_face_id(&mut self) {
            self.links.advance_face_id();
        }

        fn begin_dial(&self, peer: DialPeer<'_>) -> Result<Begun<L::Dial>, Refusal> {
            self.links.begin_dial(peer)
        }

        fn place_face(&mut self, at: usize, face: F) -> Result<(), F> {
            self.links.place_face(&mut self.table, at, face)
        }

        fn drop_face(&mut self, _: &(), at: usize) -> Option<FaceId> {
            self.links.drop_face(&mut self.table, at)
        }

        fn put_link(&mut self, at: usize, link: Link<F::Placed, L::Dial>) {
            self.links.put_link(&mut self.table, at, link);
        }

        fn put_dial(&mut self, at: usize, dial: Dial<L::Dial>) {
            self.links.put_dial(&mut self.table, at, dial);
        }

        fn face_dial(&self, at: usize) -> Option<&Dial<L::Dial>> {
            self.links.face_dial(&self.table, at)
        }

        fn end_dial(&mut self, at: usize, row: usize) -> Option<DialEndpoint> {
            self.links.end_dial(&mut self.table, at, row)
        }

        fn ask_dial(&mut self, at: usize, begun: Begun<L::Dial>) -> DialAnswer<L::Pump> {
            self.links
                .ask_dial(&mut self.table, at, begun, 0, &self.texts)
        }

        fn answer_face_dial(&mut self, _: &(), at: usize) -> Option<FaceDialAnswer<L::Pump>> {
            self.links
                .answer_face_dial(&mut self.table, at, &self.texts)
        }

        fn establish(&mut self, at: usize) {
            self.links.establish(&self.table, at);
        }

        #[cfg(feature = "listen")]
        fn node_is_held(&self, _: &(), zid: &[u8], id: FaceId) -> bool {
            self.links.node_is_held(&self.table, zid, id)
        }

        /// Whether a face's link holds input, as its handle reads it.
        fn holds_input(&self) -> bool {
            self.table.placed().any(|(_, place)| {
                place
                    .face
                    .link()
                    .wire()
                    .is_some_and(|wire| wire.holds_input())
            })
        }

        /// Whether a face's link owes its stack a write, as its handle reads it.
        fn owes_write(&self) -> bool {
            self.table.placed().any(|(_, place)| {
                place
                    .face
                    .link()
                    .wire()
                    .is_some_and(|wire| wire.owes_write())
            })
        }

        fn read_face(
            &mut self,
            _: &(),
            at: usize,
            id: FaceId,
            now_us: u64,
            answer: &mut DialAnswer<L::Pump>,
            dialled: &mut Option<DialEndpoint>,
        ) -> FaceRead {
            self.links.read_face(
                &mut self.table,
                at,
                id,
                now_us,
                answer,
                dialled,
                &self.texts,
            )
        }

        #[cfg(feature = "listen")]
        fn read_dial_node(
            &mut self,
            _: &(),
            at: usize,
            id: FaceId,
            phase: LinkPhase,
            input: LinkInput,
            over: bool,
        ) -> LinkInput {
            self.links
                .read_dial_node(&self.table, at, id, phase, input, over)
        }

        fn held_node(&self, _: &(), at: usize, id: FaceId) -> Option<SessionZid> {
            self.links.held_node(&self.table, at, id)
        }

        fn handshake_end(&self, at: usize) -> HandshakeEnd {
            self.links.handshake_end(&self.table, at)
        }

        fn abort_link(&self, at: usize) {
            self.links.abort_link(&self.table, at);
        }

        #[cfg(feature = "session-unicast-accept")]
        fn owing_waits(&self) -> OwingWaits {
            self.links.owing_waits(&self.table)
        }

        fn idle_wait(
            &mut self,
            _: &(),
            most: u64,
            now_us: &mut dyn FnMut() -> u64,
            others: impl IntoIterator<Item = LinkWait>,
            beside: Option<LinkWait>,
        ) -> IdleWait {
            self.links.idle_wait(
                &mut self.room,
                WaitedFaces::every(&self.table),
                most,
                now_us,
                others,
                beside,
            )
        }

        /// Tell what `wait` found and put its buffer back, as the reader does.
        fn waited(&mut self, wait: IdleWait) {
            self.links.seen(&self.table, &wait);
            self.room.put_back(wait);
        }

        #[cfg(any(feature = "listen", feature = "group"))]
        fn links_moved(&self) {
            self.links.links_moved(&self.table);
        }

        fn end_dials_and_ports(&mut self) {
            self.links.end_dials_and_ports(&mut self.table);
        }

        /// The end as a session's reader ends its faces, on a stack whose waits find nothing and a
        /// clock that stands: a test whose links owe at their close drains them through
        /// [`Self::end_faces_draining`].
        fn end_faces(&mut self, _: &mut (), tells_peers: bool, each: impl FnMut(&mut F)) {
            let drain = CloseDrain {
                waits: &crate::session_drive::NoWaits,
                now_us: &mut || 0,
                sleep_us: &mut |_| {},
            };
            self.links
                .end_faces(&mut self.table, tells_peers, drain, each);
        }

        /// [`Self::end_faces`], telling the peers and draining their links' closes with `drain`.
        fn end_faces_draining<W: LinkWaits>(&mut self, drain: CloseDrain<'_, W>) {
            self.links.end_faces(&mut self.table, true, drain, |_| {});
        }

        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            self.links.message_reading(&self.table)
        }
    }

    /// A record that holds its link's wire keeps the wire itself as its placed link.
    impl<S, E, N: CountKind> PlacedWire for Wire<S, E, N>
    where
        Self: FaceWire,
    {
        type Wire<'w>
            = &'w Self
        where
            Self: 'w;

        fn wire(&self) -> &Self {
            self
        }
    }

    impl PlacedWire for ApartWire {
        type Wire<'w> = &'w Self;

        fn wire(&self) -> &Self {
            self
        }
    }

    impl<W: FaceSession + ?Sized> FaceSession for &W {
        fn established(&self) -> bool {
            (**self).established()
        }

        fn node(&self) -> Option<SessionZid> {
            (**self).node()
        }

        fn reaches(&self, zid: &[u8]) -> bool {
            (**self).reaches(zid)
        }

        #[cfg(feature = "listen")]
        fn dialled(&self) -> bool {
            (**self).dialled()
        }

        #[cfg(all(feature = "listen", feature = "transport-multilink"))]
        fn joins(&self) -> bool {
            (**self).joins()
        }

        fn end(&self) {
            (**self).end();
        }

        fn tell_end(&self) {
            (**self).tell_end();
        }

        fn close_reason(&self) -> Option<CloseReason> {
            (**self).close_reason()
        }

        fn end_cause(&self) -> wz_session_core::link::LinkCause {
            (**self).end_cause()
        }

        fn closed_whole(&self) -> bool {
            (**self).closed_whole()
        }

        #[cfg(any(feature = "listen", feature = "group"))]
        fn input_seen(&self, ready: bool) {
            (**self).input_seen(ready);
        }

        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            (**self).message_reading()
        }

        #[cfg(feature = "link-loss-count")]
        fn link_loss(&self) -> Option<LinkLoss> {
            (**self).link_loss()
        }
    }

    impl<W: FaceWire + ?Sized> FaceWire for &W {
        fn finished(&self) -> bool {
            (**self).finished()
        }

        fn abort(&self) {
            (**self).abort();
        }

        fn holds_input(&self) -> bool {
            (**self).holds_input()
        }

        fn owes_write(&self) -> bool {
            (**self).owes_write()
        }

        fn owes_write_if_free(&self) -> Option<bool> {
            (**self).owes_write_if_free()
        }

        fn waits_for_buffer(&self) -> bool {
            (**self).waits_for_buffer()
        }

        fn waits_for_room(&self) -> bool {
            (**self).waits_for_room()
        }

        fn input_wait(&self) -> Option<WaitOn> {
            (**self).input_wait()
        }

        fn room_wait(&self) -> Option<WaitOn> {
            (**self).room_wait()
        }

        #[cfg(all(feature = "quic", not(feature = "session-slot")))]
        fn step_due_ms(&self) -> Option<u64> {
            (**self).step_due_ms()
        }

        fn write_owed_now(&self) {
            (**self).write_owed_now();
        }

        fn look(&self) -> WireLook {
            (**self).look()
        }

        fn close(&self) {
            (**self).close();
        }

        fn tell_close(&self) {
            (**self).tell_close();
        }

        fn close_turn(&self, now_us: u64) -> CloseTurn {
            (**self).close_turn(now_us)
        }
    }

    impl LinkCounts for ApartWire {
        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            FaceSession::message_reading(self)
        }

        #[cfg(feature = "link-loss-count")]
        fn link_loss(&self) -> Option<LinkLoss> {
            FaceSession::link_loss(self)
        }
    }

    struct TestFace {
        id: FaceId,
        link: TestLink,
        life: UnicastLink,
    }

    /// The life of a test face's link: the dial role's over two endpoints, not opened yet.
    fn idle_life() -> UnicastLink {
        life_in(&[])
    }

    /// The dial role's life over two endpoints, its open tried once, moved by `inputs` at time 0.
    fn life_in(inputs: &[LinkInput]) -> UnicastLink {
        life_as(
            LinkRole::Dial,
            wz_session_core::link_life::OpenRetry::Once,
            inputs,
        )
    }

    /// The life of a face in `role` over two endpoints, a dial and its handshake given ten
    /// seconds, its open retried as `open_retry` says and the endpoints dialled again 5 ms after
    /// none answered, moved by `inputs` at time 0.
    fn life_as(
        role: LinkRole,
        open_retry: wz_session_core::link_life::OpenRetry,
        inputs: &[LinkInput],
    ) -> UnicastLink {
        let times = wz_session_core::link_life::LinkTimes {
            open_timeout_ms: 10_000,
            redial_ms: Some(5),
            dial_look_ms: DIAL_LOOK_MS,
            accept_timeout_ms: 1,
            open_retry,
            pace: wz_session_core::link_life::PaceRule::PICO,
        };
        let mut life = UnicastLink::new(times, role, 2);
        for input in inputs {
            let _ = life.input(*input, 0);
        }
        life
    }

    /// A life waiting until 5 ms to dial again: up once, lost, then both endpoints refused.
    fn backing_off() -> UnicastLink {
        let mut life = life_in(&[
            LinkInput::Open,
            LinkInput::DialMade,
            LinkInput::HandshakeBegun,
            LinkInput::Established,
            LinkInput::Ended,
        ]);
        // Where departures are held the lost link waits for its own to be told; elsewhere the loss
        // dialled again at once.
        #[cfg(feature = "connectivity")]
        let _ = life.input(LinkInput::DepartureTold, 0);
        for input in [LinkInput::DialRefused, LinkInput::DialRefused] {
            let _ = life.input(input, 0);
        }
        life
    }

    /// A life standing by for a node another face held when its handshake ended.
    #[cfg(feature = "listen")]
    fn standing_by() -> UnicastLink {
        life_in(&[
            LinkInput::Open,
            LinkInput::DialMade,
            LinkInput::HandshakeBegun,
            LinkInput::HeldElsewhere,
        ])
    }

    /// Give the dial role's face of `faces` the life `life`.
    fn set_life<L: SessionLinks<Pump = OwnedHeapLink, Dial = Answer>>(
        faces: &mut Supervised<L>,
        life: UnicastLink,
    ) {
        faces.face_mut(0).expect("the dial role's face").life = life;
    }

    impl FaceRecord for TestFace {
        type Placed = TestWire;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Row = ();
        type Told = ();

        fn id(&self, _: &()) -> Option<FaceId> {
            Some(self.id)
        }

        fn link(&self) -> &TestLink {
            &self.link
        }

        fn link_mut(&mut self) -> &mut TestLink {
            &mut self.link
        }

        fn life<'a>(&'a self, _: &'a ()) -> Option<&'a UnicastLink> {
            Some(&self.life)
        }

        fn life_mut<'a>(&'a mut self, _: &'a mut ()) -> Option<&'a mut UnicastLink> {
            Some(&mut self.life)
        }
    }

    /// A link that reads nothing, holding input or not.
    struct Quiet {
        holds: bool,
    }

    impl SessionDatagramLink for Quiet {
        fn service(&self) {}

        fn recv_with(&self, _f: &mut dyn FnMut(&[u8])) -> bool {
            false
        }

        fn holds_input(&self) -> bool {
            self.holds
        }
    }

    /// A network that opens nothing: the dials of these tests are made by hand.
    struct Net;

    impl SessionLinks for Net {
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = Busy;
        type Waits = crate::session_drive::NoWaits;

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator(&self, _to: Locator) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_listener(&self, _at: Locator) -> Result<Busy, LinkOpenError> {
            Ok(Busy(Cell::new(0)))
        }
    }

    /// A network whose ports are each waited on by `Socket(9)` and never hold a connection: how
    /// often one was asked for a connection, and whether its ports are asked only when ready.
    #[cfg(feature = "listen")]
    struct Ports(Rc<Cell<u32>>, bool);

    #[cfg(feature = "listen")]
    impl SessionLinks for Ports {
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = Empty;
        type Waits = crate::session_drive::NoWaits;

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator(&self, _to: Locator) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_listener(&self, _at: Locator) -> Result<Empty, LinkOpenError> {
            Ok(Empty(self.0.clone(), self.1))
        }
    }

    /// A port waited on by `Socket(9)` that holds no connection, counting each time it is asked,
    /// and asked only when ready as `.1` says.
    #[cfg(feature = "listen")]
    struct Empty(Rc<Cell<u32>>, bool);

    #[cfg(feature = "listen")]
    impl LinkListener<OwnedHeapLink> for Empty {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept(&self) -> Result<Option<OpenedLink<OwnedHeapLink>>, LinkOpenError> {
            self.0.set(self.0.get() + 1);
            Ok(None)
        }

        fn input_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(9))
        }

        fn asked_when_ready(&self) -> bool {
            self.1
        }
    }

    /// A network whose ports stand where `.1` says (`LinkListener::opening`) and never hold a
    /// connection: how often one was asked for a connection.
    #[cfg(feature = "listen")]
    struct LatePorts(Rc<Cell<u32>>, Rc<Cell<PortOpen>>);

    #[cfg(feature = "listen")]
    impl SessionLinks for LatePorts {
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = Late;
        type Waits = crate::session_drive::NoWaits;

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator(&self, _to: Locator) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_listener(&self, _at: Locator) -> Result<Late, LinkOpenError> {
            Ok(Late(self.0.clone(), self.1.clone()))
        }
    }

    /// A port that stands where `.1` says and holds no connection, counting each time it is
    /// asked for one in `.0`.
    #[cfg(feature = "listen")]
    struct Late(Rc<Cell<u32>>, Rc<Cell<PortOpen>>);

    #[cfg(feature = "listen")]
    impl LinkListener<OwnedHeapLink> for Late {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept(&self) -> Result<Option<OpenedLink<OwnedHeapLink>>, LinkOpenError> {
            self.0.set(self.0.get() + 1);
            Ok(None)
        }

        fn opening(&self) -> PortOpen {
            self.1.get()
        }
    }

    /// The waits of a stack that found none of what it waited on ready.
    #[cfg(feature = "listen")]
    struct NoneReady;

    #[cfg(feature = "listen")]
    impl LinkWaits for NoneReady {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}

        fn wait_ready(&self, _on: &mut [LinkWait], _timeout_us: u64) -> usize {
            0
        }

        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
    }

    /// A port that gives a wait the first time it is asked and none after, as one whose own work
    /// came under way: how often it was asked.
    struct Busy(Cell<u32>);

    impl LinkListener<OwnedHeapLink> for Busy {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([0, 0, 0, 0], 7447)))
        }

        fn accept(&self) -> Result<Option<OpenedLink<OwnedHeapLink>>, LinkOpenError> {
            Ok(None)
        }

        fn input_wait(&self) -> Option<WaitOn> {
            let asked = self.0.get();
            self.0.set(asked + 1);
            (asked == 0).then_some(WaitOn::Socket(7))
        }
    }

    /// A dial that answers `.0` the first time it is asked, and nothing after, counting each ask
    /// in `.1` when it is given a count.
    struct Answer(
        Option<Result<OpenedLink<OwnedHeapLink>, LinkOpenError>>,
        Option<Rc<Cell<u32>>>,
    );

    impl PendingDial<OwnedHeapLink> for Answer {
        fn poll(&mut self) -> Option<Result<OpenedLink<OwnedHeapLink>, LinkOpenError>> {
            if let Some(asks) = &self.1 {
                asks.set(asks.get() + 1);
            }
            self.0.take()
        }
    }

    impl From<OpenedLink<OwnedHeapLink>> for Answer {
        fn from(opened: OpenedLink<OwnedHeapLink>) -> Self {
            Answer(Some(Ok(opened)), None)
        }
    }

    /// What a dial of one address of [`Hosts`] comes to.
    #[derive(Clone, Copy)]
    enum Says {
        /// Begun, and refused when it is asked: a connection refused once under way.
        Refused,
        /// Begun, and not answered yet.
        UnderWay,
        /// Refused before it is begun.
        RefusedAtOnce,
    }

    /// A network whose dial of each address comes to what `says` holds for it, recording the
    /// addresses it was asked to dial and the endpoint each was dialled as an address of.
    struct Hosts {
        says: alloc::vec::Vec<(core::net::SocketAddr, Says)>,
        dialled: core::cell::RefCell<alloc::vec::Vec<core::net::SocketAddr>>,
        peers: core::cell::RefCell<alloc::vec::Vec<alloc::string::String>>,
        rows: core::cell::RefCell<alloc::vec::Vec<Option<usize>>>,
    }

    impl Hosts {
        fn new(says: &[(core::net::SocketAddr, Says)]) -> Self {
            Self {
                says: says.to_vec(),
                dialled: core::cell::RefCell::new(alloc::vec::Vec::new()),
                peers: core::cell::RefCell::new(alloc::vec::Vec::new()),
                rows: core::cell::RefCell::new(alloc::vec::Vec::new()),
            }
        }
    }

    /// The endpoint the named dials of these tests reach, written as the session's first.
    const NAMED: &str = "tcp/router.example:7447";

    /// Endpoints to dial let go of are written again from the first row, up to the rows the
    /// session reserved, and those to listen on stay. Turned red by a clear that keeps a text, or
    /// one that lets go of the rows to listen on.
    #[test]
    fn endpoints_to_dial_let_go_of_are_written_again_from_the_first_row() {
        let mut texts = EndpointTexts::counted(2, 1);
        assert_eq!(texts.write_dial("tcp/10.0.0.1:7447"), Ok(0));
        assert_eq!(texts.write_dial("tcp/10.0.0.2:7447"), Ok(1));
        assert_eq!(texts.write_listen("tcp/0.0.0.0:7447"), Ok(0));
        texts.clear_dials();
        assert_eq!((texts.dials(), texts.dial_text(0)), (0, ""));
        assert_eq!(texts.listen_text(0), "tcp/0.0.0.0:7447");
        assert_eq!(texts.write_dial("udp/10.0.0.3:7447"), Ok(0));
        assert_eq!(texts.write_dial("udp/10.0.0.4:7447"), Ok(1));
        assert_eq!(
            texts.write_dial("udp/10.0.0.5:7447"),
            Err(EndpointTextRefused::Full)
        );
        assert_eq!(texts.dial_text(1), "udp/10.0.0.4:7447");
    }

    /// The session's endpoints of a named dial: `endpoint` in the first row.
    fn texts_of(endpoint: &str) -> EndpointTexts<OnUse> {
        let mut texts = EndpointTexts::counted(1, 0);
        assert_eq!(texts.write_dial(endpoint), Ok(0));
        texts
    }

    /// `dial`, a dial of the session's first endpoint [`NAMED`] over `hosts`, asked once.
    fn answered(dial: &mut Dial<Answer>, hosts: &Hosts) -> DialAnswer<OwnedHeapLink> {
        dial.answer_on::<OneTask, Hosts, OnUse>(hosts, 0, &texts_of(NAMED))
    }

    impl SessionLinks for Hosts {
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = crate::session_drive::NoListener<OwnedHeapLink>;
        type Waits = crate::session_drive::NoWaits;

        const RESOLVES: bool = true;

        /// The addresses of the host as its resolver answers them, at the name's port.
        fn resolve(
            &self,
            name: &crate::locator_text::NamedHost<'_>,
            found: &mut [core::net::SocketAddr],
        ) -> usize {
            let mut count = 0;
            for (place, (at, _)) in found.iter_mut().zip(&self.says) {
                *place = core::net::SocketAddr::new(at.ip(), name.port());
                count += 1;
            }
            count
        }

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator(&self, _to: Locator) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn begin_initiator_for(
            &self,
            to: Locator,
            peer: crate::stream_link::DialPeer<'_>,
        ) -> Result<Answer, LinkOpenError> {
            self.peers.borrow_mut().push(peer.endpoint().into());
            self.rows.borrow_mut().push(peer.row());
            self.begin_initiator(to)
        }

        fn begin_initiator(&self, to: Locator) -> Result<Answer, LinkOpenError> {
            let at = to.as_ip().expect("an IP locator").at;
            self.dialled.borrow_mut().push(at);
            let says = self
                .says
                .iter()
                .find(|(answered, _)| answered.ip() == at.ip())
                .map(|(_, says)| *says);
            match says {
                Some(Says::Refused) => Ok(Answer(Some(Err(LinkOpenError::Refused)), None)),
                Some(Says::UnderWay) => Ok(Answer(None, None)),
                Some(Says::RefusedAtOnce) | None => Err(LinkOpenError::Unsupported),
            }
        }
    }

    /// A named host's dial begun on `hosts` (`crate::dial::begin`): its first address the
    /// network begins, and the rest; or why none began.
    fn named_dial(hosts: &Hosts) -> Result<Dial<Answer>, Refusal> {
        crate::dial::begin::<OneTask, Hosts>(DialPeer::of(NAMED), hosts).map(Dial::begun)
    }

    /// The loopback addresses a name stands for, IPv6 first as a resolver sorts them.
    fn loopbacks() -> (core::net::SocketAddr, core::net::SocketAddr) {
        (
            core::net::SocketAddr::from(([0u16, 0, 0, 0, 0, 0, 0, 1], 7447)),
            core::net::SocketAddr::from(([127, 0, 0, 1], 7447)),
        )
    }

    /// A dial of a host whose first address is refused once under way passes to the next address
    /// in the order the resolver answered, and is under way again; the address refused at once
    /// is passed over the same way. Turned red by a refused address ending the dial while another
    /// is left (`Dial::answer_on`), or by an address dialled out of its order or twice
    /// (`HostWalk::pass_on`).
    #[cfg(feature = "dial-in-flight")]
    #[test]
    fn a_dial_refused_later_passes_to_the_hosts_next_address() {
        let (v6, v4) = loopbacks();
        let hosts = Hosts::new(&[(v6, Says::Refused), (v4, Says::UnderWay)]);
        let Ok(mut dial) = named_dial(&hosts) else {
            panic!("the first address is begun");
        };
        assert!(
            answered(&mut dial, &hosts).is_none(),
            "under way at the second"
        );
        assert_eq!(*hosts.dialled.borrow(), vec![v6, v4]);
        assert_eq!(dial.walk.left(), 0);

        let hosts = Hosts::new(&[(v6, Says::RefusedAtOnce), (v4, Says::UnderWay)]);
        let Ok(mut dial) = named_dial(&hosts) else {
            panic!("the second address is begun");
        };
        assert!(answered(&mut dial, &hosts).is_none());
        assert_eq!(*hosts.dialled.borrow(), vec![v6, v4], "each address once");
    }

    /// Every address of a host is begun as an address of the endpoint dialled, the one a refusal
    /// under way passes to as the first, so a secure channel checks each by the name written and
    /// makes it of that endpoint's material: the endpoint is read from the session's row the dial
    /// reaches, and named by that row, though another row holds the same text. Turned red by an
    /// address begun with no endpoint (`SessionLinks::begin_initiator` called by
    /// `crate::dial::begin`, or `HostWalk::pass_on` handed no peer), or by a next address begun
    /// as another row's.
    #[cfg(feature = "dial-in-flight")]
    #[test]
    fn every_address_of_a_host_is_dialled_as_its_endpoint() {
        const TLS: &str = "tls/router.example:7447";
        let (v6, v4) = loopbacks();
        let hosts = Hosts::new(&[(v6, Says::Refused), (v4, Says::UnderWay)]);
        let begun = crate::dial::begin::<OneTask, Hosts>(DialPeer::in_row(TLS, 1), &hosts);
        let Ok(begun) = begun else {
            panic!("the first address is begun");
        };
        let mut dial = Dial::begun(begun);
        let mut texts = EndpointTexts::counted(2, 0);
        assert_eq!(texts.write_dial(TLS), Ok(0));
        assert_eq!(texts.write_dial(TLS), Ok(1));
        assert!(dial
            .answer_on::<OneTask, Hosts, OnUse>(&hosts, 1, &texts)
            .is_none());
        assert_eq!(*hosts.dialled.borrow(), vec![v6, v4]);
        assert_eq!(*hosts.peers.borrow(), [TLS, TLS]);
        assert_eq!(*hosts.rows.borrow(), [Some(1), Some(1)], "the row dialled");
        assert_eq!(
            crate::stream_link::DialPeer::of(TLS).host_name(),
            Some("router.example"),
            "the name the channel checks"
        );
    }

    /// A dial of a host every address of which is refused answers one refusal, once, at the step
    /// that asks the last address it dialled, each address dialled in turn; a host no address of
    /// which begins is no dial, refused as its last address was. Turned red by a refusal for each
    /// address, or one answered before the last address was tried.
    #[cfg(feature = "dial-in-flight")]
    #[test]
    fn a_dial_whose_every_address_is_refused_answers_one_refusal() {
        let (v6, v4) = loopbacks();
        let hosts = Hosts::new(&[(v6, Says::Refused), (v4, Says::Refused)]);
        let Ok(mut dial) = named_dial(&hosts) else {
            panic!("the first address is begun");
        };
        assert!(
            answered(&mut dial, &hosts).is_none(),
            "the first refusal passes the dial to the second address"
        );
        assert_eq!(*hosts.dialled.borrow(), vec![v6, v4]);
        assert!(matches!(
            answered(&mut dial, &hosts),
            Some(Err(LinkOpenError::Refused))
        ));
        assert_eq!(
            *hosts.dialled.borrow(),
            vec![v6, v4],
            "no address dialled twice"
        );
        assert!(answered(&mut dial, &hosts).is_none(), "answered once");

        let hosts = Hosts::new(&[(v6, Says::RefusedAtOnce), (v4, Says::RefusedAtOnce)]);
        assert_eq!(
            named_dial(&hosts).err(),
            Some(Refusal::Link(LinkOpenError::Unsupported)),
            "no address begins"
        );
        assert_eq!(*hosts.dialled.borrow(), vec![v6, v4]);
    }

    /// A dial of an address is the network's dial of it, with no address to pass to; a host that
    /// resolves to no address is refused as a link the other end did not take, which a later
    /// dial may find; a host over links without a resolver is refused by the locator before the
    /// resolver is asked, through the faces' own entry, with no dial asked of the network; a
    /// `tls/` host is resolved and dialled as any host is, each address as an address of its
    /// endpoint. Each refusal says why; the caller, which knows the endpoint, names it.
    /// Turned red by an address dialled as a name, by a host of no address begun or refused for
    /// good, by a name dialled that no dial of a name reaches, or by a refusal under another reason
    /// (`crate::dial::begin`).
    #[test]
    fn a_dial_begins_at_an_address_or_refuses_a_name_it_cannot_reach() {
        use wz_session_core::transport_refusal::DialRefused;

        let (_, v4) = loopbacks();
        let hosts = Hosts::new(&[(v4, Says::UnderWay)]);
        let Ok(begun) =
            crate::dial::begin::<OneTask, Hosts>(DialPeer::of("tcp/127.0.0.1:7447"), &hosts)
        else {
            panic!("an address is dialled");
        };
        assert!(begun.pending.0.is_none(), "under way at the address");
        #[cfg(feature = "dial-in-flight")]
        assert_eq!(begun.walk.left(), 0, "an address has none to pass to");
        assert_eq!(*hosts.dialled.borrow(), vec![v4]);

        let nowhere = Hosts::new(&[]);
        assert_eq!(
            named_dial(&nowhere).err(),
            Some(Refusal::Link(LinkOpenError::Refused))
        );
        assert!(nowhere.dialled.borrow().is_empty());

        let hosts = Hosts::new(&[(v4, Says::UnderWay)]);
        let tls =
            crate::dial::begin::<OneTask, Hosts>(DialPeer::of("tls/router.example:7447"), &hosts);
        assert!(tls.is_ok(), "a tls/ host is dialled");
        assert_eq!(*hosts.dialled.borrow(), vec![v4]);
        assert_eq!(*hosts.peers.borrow(), ["tls/router.example:7447"]);

        let faces = supervisor(Link::Idle, 1);
        assert_eq!(
            faces
                .begin_dial(DialPeer::of("tcp/router.example:7447"))
                .err(),
            Some(Refusal::Locator(DialRefused::NoResolver))
        );
    }

    /// Without `dial-in-flight` a dial keeps no address to pass to: a host's address refused once
    /// under way is the dial's refusal, answered once, and the host's next address is never
    /// dialled; an address refused at once is passed over within the call that begins the dial, as
    /// with it, and a host every address of which is refused at once is no dial. Turned red by an
    /// `answer_on` that passes a later refusal on (`HostWalk::pass_on`), or by a `begin` that
    /// stops at the first address refused at once.
    #[cfg(not(feature = "dial-in-flight"))]
    #[test]
    fn a_dial_without_dials_in_flight_is_refused_by_the_address_it_was_under_way_to() {
        let (v6, v4) = loopbacks();
        let hosts = Hosts::new(&[(v6, Says::Refused), (v4, Says::UnderWay)]);
        let Ok(mut dial) = named_dial(&hosts) else {
            panic!("the first address is begun");
        };
        assert!(matches!(
            answered(&mut dial, &hosts),
            Some(Err(LinkOpenError::Refused))
        ));
        assert_eq!(
            *hosts.dialled.borrow(),
            vec![v6],
            "the next address is never dialled"
        );
        assert!(answered(&mut dial, &hosts).is_none(), "answered once");

        let hosts = Hosts::new(&[(v6, Says::RefusedAtOnce), (v4, Says::UnderWay)]);
        let Ok(mut dial) = named_dial(&hosts) else {
            panic!("the second address is begun");
        };
        assert!(
            answered(&mut dial, &hosts).is_none(),
            "under way at the second"
        );
        assert_eq!(*hosts.dialled.borrow(), vec![v6, v4], "each address once");

        let hosts = Hosts::new(&[(v6, Says::RefusedAtOnce), (v4, Says::RefusedAtOnce)]);
        assert_eq!(
            named_dial(&hosts).err(),
            Some(Refusal::Link(LinkOpenError::Unsupported)),
            "no address begins"
        );
        assert_eq!(*hosts.dialled.borrow(), vec![v6, v4]);
    }

    /// A dial of one of the session's endpoints that answers `answer`, for a face to be given
    /// ([`LinkSupervisor::put_dial`]).
    fn dialing(answer: Option<Result<OpenedLink<OwnedHeapLink>, LinkOpenError>>) -> Dial<Answer> {
        Dial::new(Answer(answer, None))
    }

    fn session(established: bool, node: Option<&[u8]>) -> Session {
        Session {
            established,
            node: node.map(|zid| SessionZid::new(zid).expect("a zid")),
            #[cfg(feature = "listen")]
            dialled: false,
            #[cfg(all(feature = "listen", feature = "transport-multilink"))]
            joins: false,
            ended: Rc::new(Cell::new(0)),
            told: Rc::new(Cell::new(0)),
            closed: None,
            #[cfg(any(feature = "listen", feature = "group"))]
            seen: Rc::new(Cell::new(None)),
            #[cfg(feature = "resource-snapshot")]
            messages: Rc::new(Cell::new(0)),
        }
    }

    /// A link whose close's turn notes how often its session had been told it ends when the
    /// turn reached it.
    struct Turned {
        told: Rc<Cell<u32>>,
        told_at_turn: Rc<Cell<Option<u32>>>,
    }

    impl SessionDatagramLink for Turned {
        fn service(&self) {}

        fn recv_with(&self, _f: &mut dyn FnMut(&[u8])) -> bool {
            false
        }

        fn close_turn(&self, _now_us: u64) -> CloseTurn {
            self.told_at_turn.set(Some(self.told.get()));
            CloseTurn::Ended
        }
    }

    /// A turn of a link's close tells the link first, so a link whose tell missed it (another
    /// thread held its place then) writes its Close before the turn ends its stream; the turn of a
    /// link not established tells nothing and reaches nothing. The CONTROL is the link before its
    /// turn, told nothing. Turned red by a turn that drains a link it has not told (`Wire`'s
    /// `FaceWire::close_turn`), which ends the stream with no Close.
    #[test]
    fn a_close_turn_tells_its_link_before_it_reaches_it() {
        for established in [true, false] {
            let session = session(established, None);
            let told = Rc::clone(&session.told);
            let told_at_turn = Rc::new(Cell::new(None));
            let link = Turned {
                told: Rc::clone(&told),
                told_at_turn: Rc::clone(&told_at_turn),
            };
            let wire = wire_over(session, Rc::new(HeldEnd::default()), link);
            assert_eq!(told.get(), 0, "CONTROL: told nothing yet");
            assert_eq!(wire.close_turn(0), CloseTurn::Ended);
            if established {
                assert_eq!(
                    told_at_turn.get(),
                    Some(1),
                    "told before the turn reached it"
                );
            } else {
                assert_eq!(told.get(), 0, "a link not established is told nothing");
                assert_eq!(told_at_turn.get(), None, "and its turn reaches nothing");
            }
        }
    }

    /// The end of a test's link that owns the link beside its end: the end goes first, then the
    /// owner.
    struct Owning<E> {
        end: E,
        _owner: CellOwner<dyn SessionDatagramLink>,
    }

    impl<E: LinkEnd> LinkEnd for Owning<E> {
        fn finished(&self) -> bool {
            self.end.finished()
        }

        fn abort(&self) {
            self.end.abort();
        }
    }

    /// The wires of these tests: their link held by the end beside the wire's session, read by a
    /// reference that counts nothing.
    type TestWire<E = TaskEnd> = Wire<Session, Owning<E>, OneTask>;

    /// `link` in a cell of its own, held by an owner `end` keeps beside it, and a reference on the
    /// link as its own type, read while the owner lives.
    fn owning<L: SessionDatagramLink + 'static, E>(link: L, end: E) -> (Owning<E>, CellRef<L>) {
        let whole = CellRc::try_boxed(link).expect("the heap has room");
        let Ok(owner) = CellOwner::of_only(whole) else {
            panic!("a cell made just now has one handle");
        };
        // SAFETY: the reference is read while the owner lives: the test's wire reads it only while
        // the end that keeps the owner stands.
        let read = unsafe { owner.reference() };
        // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
        let owner = unsafe {
            owner.unsize(|value| -> core::ptr::NonNull<dyn SessionDatagramLink> { value })
        };
        (Owning { end, _owner: owner }, read)
    }

    /// A wire over `link`, read behind the table of the session's link, ended by `end`, which owns
    /// the link.
    fn wire_over<L: SessionDatagramLink + 'static, E: LinkEnd>(
        session: Session,
        end: E,
        link: L,
    ) -> TestWire<E> {
        let (end, read) = owning(link, end);
        let read = <L as DynLink>::ref_into_dyn(read);
        let (input_wait, room_wait) = (read.input_wait(), read.room_wait());
        Wire::over::<dyn SessionDatagramLink>(session, end, read, input_wait, room_wait)
    }

    /// A wire whose task has ended when `finished`, over a link that holds input when `holds`.
    fn wire(
        local: &CoopLocalSet<Still>,
        session: Session,
        holds: bool,
        finished: bool,
    ) -> TestWire {
        let task = local.spawn_local(async { DriverOutcome::Terminated });
        if finished {
            local.run_until_idle();
        }
        wire_over(session, task, Quiet { holds })
    }

    /// The end of a link its owner steps itself: finished once its last step said so, and asked
    /// to end by an abort it keeps for the owner.
    #[derive(Default)]
    struct HeldEnd {
        finished: Cell<bool>,
        aborted: Cell<bool>,
    }

    impl LinkEnd for Rc<HeldEnd> {
        fn finished(&self) -> bool {
            self.finished.get()
        }

        fn abort(&self) {
            self.aborted.set(true);
        }
    }

    /// A wire reads its link's end through the end it was made with, whichever it is: a task's
    /// handle, or the end of a link whose session its owner steps itself. Turned red by a wire
    /// that reads or ends a task of its own beside the end it was given.
    #[test]
    fn a_wire_ends_its_link_by_the_end_it_was_made_with() {
        let end = Rc::new(HeldEnd::default());
        let wire = wire_over(session(true, None), Rc::clone(&end), Quiet { holds: false });
        assert!(!wire.finished(), "CONTROL: a link whose session runs");
        end.finished.set(true);
        assert!(wire.finished(), "the wire read the end it was given");
        assert!(!end.aborted.get(), "CONTROL: nothing ended the link yet");
        wire.abort();
        assert!(
            end.aborted.get(),
            "the wire's abort reached the end it was given"
        );
    }

    /// A wire reads its link's facts the same whether the link is handed to it as the stack's own
    /// type, as a closed set keeps it, or behind the link's table, as an open set keeps it. Turned
    /// red by a wire that reads a link of its own type through anything but that link: its answers
    /// would be the provided ones, no input held and no write owed.
    #[test]
    fn a_wire_reads_its_links_facts_as_its_own_type_or_behind_the_table() {
        for holds in [false, true] {
            let end = Rc::new(HeldEnd::default());
            let (own_end, own) = owning(Quiet { holds }, Rc::clone(&end));
            let of_own: TestWire<Rc<HeldEnd>> =
                Wire::over::<Quiet>(session(true, None), own_end, own, None, None);
            let of_table = wire_over(session(true, None), end, Quiet { holds });
            assert_eq!(of_own.holds_input(), holds, "the link of its own type");
            assert_eq!(of_table.holds_input(), holds, "the link behind its table");
        }
        for owes in [false, true] {
            let waited = || Waited {
                on: WaitOn::Socket(3),
                owes,
            };
            let end = Rc::new(HeldEnd::default());
            let (own_end, own) = owning(waited(), Rc::clone(&end));
            let of_own: TestWire<Rc<HeldEnd>> =
                Wire::over::<Waited>(session(true, None), own_end, own, None, None);
            let of_table = wire_over(session(true, None), end, waited());
            assert_eq!(of_own.owes_write(), owes, "the link of its own type");
            assert_eq!(of_table.owes_write(), owes, "the link behind its table");
            assert_eq!(
                FaceWire::owes_write_if_free(&of_own),
                Some(owes),
                "the link of its own type, its send half free"
            );
        }
    }

    /// A link its owner waits on by `on`, owing its stack a write when `owes`.
    struct Waited {
        on: WaitOn,
        owes: bool,
    }

    impl SessionDatagramLink for Waited {
        fn service(&self) {}

        fn recv_with(&self, _f: &mut dyn FnMut(&[u8])) -> bool {
            false
        }

        fn owes_write(&self) -> bool {
            self.owes
        }

        fn input_wait(&self) -> Option<WaitOn> {
            Some(self.on)
        }
    }

    /// A link its owner waits on by `on`, whose stack has a timer of its own due in `due_ms`.
    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    struct Timed {
        on: WaitOn,
        due_ms: Option<u64>,
    }

    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    impl SessionDatagramLink for Timed {
        fn service(&self) {}

        fn recv_with(&self, _f: &mut dyn FnMut(&[u8])) -> bool {
            false
        }

        fn input_wait(&self) -> Option<WaitOn> {
            Some(self.on)
        }

        fn step_due_ms(&self) -> Option<u64> {
            self.due_ms
        }
    }

    /// A read's wait on a link whose stack has a timer of its own ends when the timer falls due,
    /// sooner than the read's own bound; a link with no timer leaves the bound as it is. A stack
    /// due now makes no wait at all (`IdleWait::None`), so the read steps every face, as for a
    /// link that holds input: what another user of the socket took off the port waits in the
    /// stack, where a look at the port finds nothing. Turned red by a wait that reads no link's
    /// timer (`FaceWire::step_due_ms` unread in `LinkSupervisor::idle_wait`), one that lets a
    /// later timer stretch the bound, or one that makes a stack due now a look of no time on its
    /// port (`holds |= left_ms == 0` dropped: a QUIC link's input a listener's drive took is not
    /// read until the next datagram).
    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    #[test]
    fn a_link_s_own_timer_bounds_the_read_s_wait() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        for (due_ms, bound) in [
            (None, Some(10_000)),
            (Some(4), Some(4_000)),
            (Some(25), Some(10_000)),
            (Some(0), None),
        ] {
            let task = local.spawn_local(async { DriverOutcome::Terminated });
            let link = Timed {
                on: WaitOn::Socket(3),
                due_ms,
            };
            let mut faces = supervisor(Link::Placed(wire_over(session(true, None), task, link)), 1);
            let Supervised {
                links, room, table, ..
            } = &mut faces;
            let wait = links.idle_wait(
                room,
                WaitedFaces::beside(&*table, LentRows::of(&[0])),
                10_000,
                &mut || 0u64,
                core::iter::empty(),
                None,
            );
            match bound {
                Some(bound) => assert!(
                    matches!(wait, IdleWait::Input { us, ref on, .. }
                        if us == bound && *on == [LinkWait::input(WaitOn::Socket(3))]),
                    "a timer due in {due_ms:?}"
                ),
                None => assert!(
                    matches!(wait, IdleWait::None),
                    "a stack due now makes no wait"
                ),
            }
            faces.waited(wait);
        }
    }

    /// A network whose ports are each waited on by `Socket(9)`, hold no connection, and have a
    /// timer of their own due in what `.0` holds.
    #[cfg(all(feature = "listen", feature = "quic", not(feature = "session-slot")))]
    struct TimedPorts(Rc<Cell<Option<u64>>>);

    #[cfg(all(feature = "listen", feature = "quic", not(feature = "session-slot")))]
    impl SessionLinks for TimedPorts {
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = TimedPort;
        type Waits = crate::session_drive::NoWaits;

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator(&self, _to: Locator) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_listener(&self, _at: Locator) -> Result<TimedPort, LinkOpenError> {
            Ok(TimedPort(self.0.clone()))
        }
    }

    /// A port of [`TimedPorts`].
    #[cfg(all(feature = "listen", feature = "quic", not(feature = "session-slot")))]
    struct TimedPort(Rc<Cell<Option<u64>>>);

    #[cfg(all(feature = "listen", feature = "quic", not(feature = "session-slot")))]
    impl LinkListener<OwnedHeapLink> for TimedPort {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept(&self) -> Result<Option<OpenedLink<OwnedHeapLink>>, LinkOpenError> {
            Ok(None)
        }

        fn input_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(9))
        }

        fn step_due_ms(&self) -> Option<u64> {
            self.0.get()
        }
    }

    /// A read's wait on a port whose stack has a timer of its own (a handshake's flight to send
    /// again) ends when the timer falls due, sooner than the read's own bound, and at once for one
    /// due now; a port with no timer leaves the bound as it is. Turned red by a wait that reads no
    /// port's timer (`LinkListener::step_due_ms` unread in `LinkSupervisor::idle_wait`), or one
    /// that lets a later timer stretch the bound.
    #[cfg(all(feature = "listen", feature = "quic", not(feature = "session-slot")))]
    #[test]
    fn a_port_s_own_timer_bounds_the_read_s_wait() {
        let due = Rc::new(Cell::new(None));
        let mut faces: Supervised<TimedPorts> = Supervised::new(
            TimedPorts(due.clone()),
            TestFace {
                life: idle_life(),
                id: 100,
                link: Link::Idle,
            },
            1,
            2,
        )
        .expect("the heap holds two waits");
        faces
            .listen(
                Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                None,
            )
            .expect("the port is bound");
        for (due_ms, bound) in [
            (None, 10_000),
            (Some(4), 4_000),
            (Some(25), 10_000),
            (Some(0), 0),
        ] {
            due.set(due_ms);
            let wait = faces.idle_wait(&(), 10_000, &mut || 0u64, [], None);
            assert!(
                matches!(wait, IdleWait::Input { us, ref on, .. }
                    if us == bound && *on == [LinkWait::input(WaitOn::Socket(9))]),
                "a timer due in {due_ms:?}"
            );
            faces.waited(wait);
        }
    }

    /// A network whose ports count in `.0` each waker they are given
    /// (`LinkListener::wake_on_progress`), waking it once as they take it, and which counts in
    /// `.1` the wakers its dials were given (`SessionLinks::wake_on_progress`).
    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    struct WakingPorts(Rc<Cell<u32>>, Cell<u32>);

    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    impl SessionLinks for WakingPorts {
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = WakingPort;
        type Waits = crate::session_drive::NoWaits;

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator(&self, _to: Locator) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_listener(&self, _at: Locator) -> Result<WakingPort, LinkOpenError> {
            Ok(WakingPort(self.0.clone()))
        }

        #[cfg(feature = "quic")]
        fn wake_on_progress(&mut self, _waker: &core::task::Waker) {
            self.1.set(self.1.get() + 1);
        }
    }

    /// A network whose ports are each waited on by `Socket(9)`, asked only when ready while no work
    /// of their own is under way (`.0`), and never hold a connection: an accept starts such work
    /// when `.1` says so, and the port says an accept may start it
    /// (`LinkListener::accept_may_start_work`) as `.2` does.
    #[cfg(feature = "listen")]
    struct WorkingPorts(Rc<Cell<bool>>, bool, bool);

    #[cfg(feature = "listen")]
    impl SessionLinks for WorkingPorts {
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = WorkingPort;
        type Waits = crate::session_drive::NoWaits;

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator(&self, _to: Locator) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_listener(&self, _at: Locator) -> Result<WorkingPort, LinkOpenError> {
            Ok(WorkingPort(self.0.clone(), self.1, self.2))
        }
    }

    /// A port of [`WorkingPorts`].
    #[cfg(feature = "listen")]
    struct WorkingPort(Rc<Cell<bool>>, bool, bool);

    #[cfg(feature = "listen")]
    impl LinkListener<OwnedHeapLink> for WorkingPort {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept(&self) -> Result<Option<OpenedLink<OwnedHeapLink>>, LinkOpenError> {
            if self.1 {
                self.0.set(true);
            }
            Ok(None)
        }

        fn input_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(9))
        }

        fn asked_when_ready(&self) -> bool {
            !self.0.get()
        }

        fn accept_may_start_work(&self) -> bool {
            self.2
        }

        // The work under way waits for room on the port's socket.
        #[cfg(feature = "secure-stream")]
        fn waits_for_room(&self) -> bool {
            self.0.get()
        }
    }

    /// A port whose own work waits for room on what it names is waited on for room there as well
    /// as for input, gathered anew once that work is under way. CONTROL: a port with no work
    /// under way is waited on for input alone. Turned red by a gather that waits on a port for
    /// input alone (`LinkSupervisor::idle_wait` reading no `LinkListener::waits_for_room`).
    #[cfg(all(feature = "listen", feature = "secure-stream"))]
    #[test]
    fn a_port_whose_work_waits_for_room_is_waited_on_for_room() {
        for starts in [true, false] {
            let busy = Rc::new(Cell::new(false));
            let mut faces: Supervised<WorkingPorts> = Supervised::new(
                WorkingPorts(busy.clone(), starts, true),
                TestFace {
                    life: idle_life(),
                    id: 100,
                    link: Link::Idle,
                },
                1,
                2,
            )
            .expect("the heap holds two waits");
            faces
                .listen(
                    Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                    None,
                )
                .expect("the port is bound");
            let mut wait = faces.idle_wait(&(), 10_000, &mut || 0u64, [], None);
            assert!(
                matches!(&wait, IdleWait::Input { on, .. }
                    if *on == [LinkWait::input(WaitOn::Socket(9))]),
                "CONTROL: nothing under way, input alone"
            );
            wait.wait(&crate::session_drive::NoWaits, |_| panic!("no sleep"));
            faces.waited(wait);
            assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
            let wait = faces.idle_wait(&(), 10_000, &mut || 0u64, [], None);
            let expected = if starts {
                LinkWait::input_or_room(WaitOn::Socket(9))
            } else {
                LinkWait::input(WaitOn::Socket(9))
            };
            assert!(
                matches!(&wait, IdleWait::Input { on, .. } if *on == [expected]),
                "work under way waits for room too: {starts}"
            );
            faces.waited(wait);
        }
    }

    /// A port whose accept, asked once a wait found it ready, set work of its own under way is
    /// asked at every step from then on, before any wait reads it again: what the work waits for
    /// is no wait the port named, and a read on its kept set gathers none anew. CONTROL: a port
    /// whose accept starts nothing is asked again only once a wait finds it ready, and so is one
    /// that says no accept of its starts work (`LinkListener::accept_may_start_work`), which is not
    /// asked how it stands after an accept. Turned red by an `accept_at` that leaves the port named
    /// by the wait it was found ready by (`Listening::on` kept), whose work then waits for a wait
    /// gathered anew, or by one that asks again a port that says its accept starts nothing.
    #[cfg(feature = "listen")]
    #[test]
    fn a_port_whose_accept_starts_work_is_asked_at_every_step_from_then_on() {
        for (starts, says) in [(true, true), (false, true), (true, false)] {
            let asked_again = starts && says;
            let busy = Rc::new(Cell::new(false));
            let mut faces: Supervised<WorkingPorts> = Supervised::new(
                WorkingPorts(busy.clone(), starts, says),
                TestFace {
                    life: idle_life(),
                    id: 100,
                    link: Link::Idle,
                },
                1,
                2,
            )
            .expect("the heap holds two waits");
            faces
                .listen(
                    Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                    None,
                )
                .expect("the port is bound");
            let mut wait = faces.idle_wait(&(), 10_000, &mut || 0u64, [], None);
            wait.wait(&crate::session_drive::NoWaits, |_| panic!("no sleep"));
            faces.waited(wait);
            assert!(faces.ports_to_ask(), "the wait found the port ready");
            let moves = faces.moves();
            assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
            assert_eq!(busy.get(), starts);
            assert_eq!(
                faces.ports_to_ask(),
                asked_again,
                "a port whose accept started work is asked at every step; \
                 CONTROL: one that started none waits to be found ready \
                 ({starts}, {says})"
            );
            assert_eq!(
                faces.moves() != moves,
                asked_again,
                "a port that came to be asked at every step is a move ({starts}, {says})"
            );
        }
    }

    /// A network whose ports give no wait, are asked only when ready, and never hold a connection:
    /// how often one was asked for a connection.
    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    struct DormantPorts(Rc<Cell<u32>>);

    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    impl SessionLinks for DormantPorts {
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = DormantPort;
        type Waits = crate::session_drive::NoWaits;

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor(&self, _port: u16) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator(&self, _to: Locator) -> Result<OpenedLink<OwnedHeapLink>, LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_listener(&self, _at: Locator) -> Result<DormantPort, LinkOpenError> {
            Ok(DormantPort(self.0.clone()))
        }
    }

    /// A port of [`DormantPorts`].
    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    struct DormantPort(Rc<Cell<u32>>);

    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    impl LinkListener<OwnedHeapLink> for DormantPort {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept(&self) -> Result<Option<OpenedLink<OwnedHeapLink>>, LinkOpenError> {
            self.0.set(self.0.get() + 1);
            Ok(None)
        }

        fn asked_when_ready(&self) -> bool {
            true
        }
    }

    /// A port asked only when ready that gives no wait (a line a link holds) sleeps once the
    /// session gave it its wake and a read waits on that wake beside the links: it is asked for
    /// nothing, is no port to ask, and the read waits its whole bound for the wake. CONTROL: given
    /// no wake, the same port is asked at every look and bounds the read at a look of a
    /// millisecond. Turned red by a sleeping port that is asked (`accept_at`), counted to ask
    /// (`ports_to_ask`), or that bounds the wait at a look (`idle_wait`), and by one that sleeps
    /// with no wake to end its sleep.
    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    #[test]
    fn a_port_with_nothing_to_wait_on_sleeps_until_its_wake() {
        for woken in [true, false] {
            let asked = Rc::new(Cell::new(0));
            let mut faces: Supervised<DormantPorts> = Supervised::new(
                DormantPorts(asked.clone()),
                TestFace {
                    life: idle_life(),
                    id: 100,
                    link: Link::Idle,
                },
                1,
                2,
            )
            .expect("the heap holds two waits");
            faces
                .listen(
                    Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                    None,
                )
                .expect("the port is bound");
            if woken {
                let tally = alloc::sync::Arc::new(WakeTally(core::sync::atomic::AtomicU32::new(0)));
                faces.links.wake_links_with(core::task::Waker::from(tally));
            }
            let wake = LinkWait::input(WaitOn::Wake(0));
            let wait = faces.idle_wait(&(), 10_000, &mut || 0u64, [], Some(wake));
            let us = match &wait {
                IdleWait::Input { on, us, .. } if *on == [wake] => Some(*us),
                _ => None,
            };
            faces.waited(wait);
            assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
            if woken {
                assert_eq!(us, Some(10_000), "the read waits its bound for the wake");
                assert!(!faces.ports_to_ask(), "a sleeping port is no port to ask");
                assert_eq!(asked.get(), 0, "and is asked for nothing");
            } else {
                assert_eq!(
                    us,
                    Some(1_000),
                    "CONTROL: a port with no wake is looked at again"
                );
                assert!(faces.ports_to_ask(), "CONTROL: and asked at every look");
                assert_eq!(asked.get(), 1, "CONTROL: asked");
            }
        }
    }

    /// A port of [`WakingPorts`].
    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    struct WakingPort(Rc<Cell<u32>>);

    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    impl LinkListener<OwnedHeapLink> for WakingPort {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept(&self) -> Result<Option<OpenedLink<OwnedHeapLink>>, LinkOpenError> {
            Ok(None)
        }

        fn wake_on_progress(&self, waker: &core::task::Waker) {
            self.0.set(self.0.get() + 1);
            waker.wake_by_ref();
        }
    }

    /// A waker that counts its wakes.
    #[derive(Default)]
    struct WakeTally(core::sync::atomic::AtomicU32);

    impl alloc::task::Wake for WakeTally {
        fn wake(self: alloc::sync::Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &alloc::sync::Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The session's wake reaches every port: one listened on before the session gave it, as it
    /// is given, and one listened on after, as it listens. CONTROL: a port listened on before any
    /// wake is given is handed none. Turned red by a supervisor that hands the wake only to the
    /// ports it holds then (`LinkSupervisor::keep_listener` handing none), or only to those it
    /// listens on after (`LinkSupervisor::wake_links_with` walking no port), or, in a build
    /// with QUIC, one that keeps it from the stack's dials (`LinkSupervisor::wake_links_with`
    /// handing the links none).
    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    #[test]
    fn every_port_is_handed_the_session_s_wake_whenever_it_listens() {
        let handed = Rc::new(Cell::new(0));
        let mut faces: Supervised<WakingPorts> = Supervised::new(
            WakingPorts(handed.clone(), Cell::new(0)),
            TestFace {
                life: idle_life(),
                id: 100,
                link: Link::Idle,
            },
            1,
            2,
        )
        .expect("the heap holds two waits");
        faces.links.count_ports(2);
        let at = Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)));
        faces
            .links
            .listen(at, "", 0, None)
            .expect("the first port is bound");
        assert_eq!(handed.get(), 0, "CONTROL: no wake given yet");
        let tally = alloc::sync::Arc::new(WakeTally(core::sync::atomic::AtomicU32::new(0)));
        faces
            .links
            .wake_links_with(core::task::Waker::from(tally.clone()));
        assert_eq!(handed.get(), 1, "the port held is handed the wake");
        let dials_handed = faces.links.links.1.get();
        #[cfg(feature = "quic")]
        assert_eq!(dials_handed, 1, "the stack is handed it for its dials");
        #[cfg(not(feature = "quic"))]
        assert_eq!(dials_handed, 0, "a build without QUIC hands its dials none");
        faces
            .links
            .listen(at, "", 1, None)
            .expect("the second port is bound");
        assert_eq!(handed.get(), 2, "a port listened on after is handed it too");
        assert_eq!(
            tally.0.load(Ordering::Relaxed),
            2,
            "each port was handed the session's wake"
        );
    }

    /// An established wire over a link waited on by `on`, owing a write when `owes`.
    fn waited_wire(local: &CoopLocalSet<Still>, on: WaitOn, owes: bool) -> TestWire {
        let task = local.spawn_local(async { DriverOutcome::Terminated });
        wire_over(session(true, None), task, Waited { on, owes })
    }

    /// What a wait of a stack was asked last: how many entries, for how long.
    #[derive(Default)]
    struct Asked {
        entries: core::sync::atomic::AtomicUsize,
        us: core::sync::atomic::AtomicU64,
    }

    impl LinkWaits for Asked {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, on: &[LinkWait], timeout_us: u64) {
            self.entries.store(on.len(), Ordering::Relaxed);
            self.us.store(timeout_us, Ordering::Relaxed);
        }

        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
    }

    fn supervisor(link: TestLink, faces: usize) -> Supervised<Net> {
        supervisor_of(link, faces)
    }

    /// [`supervisor`] of a table that holds `NP` places, for a test whose faces are more than
    /// the default table holds in some build.
    fn supervisor_of<const NP: usize>(
        link: TestLink,
        faces: usize,
    ) -> Supervised<Net, TestFace, NP> {
        Supervised::new(
            Net,
            TestFace {
                id: 100,
                link,
                life: idle_life(),
            },
            faces,
            2,
        )
        .expect("the heap holds two waits")
    }

    /// What a face holds of a link whose parts lie apart from it: a handle that reads and ends
    /// the link as the parts answer, which it is told here.
    struct ApartWire {
        holds: bool,
        owes: bool,
        finished: bool,
        aborted: Rc<Cell<u32>>,
        /// The ends the link was told, counted by whichever thread tells one.
        ended: alloc::sync::Arc<core::sync::atomic::AtomicU32>,
    }

    impl FaceSession for ApartWire {
        fn established(&self) -> bool {
            true
        }

        fn node(&self) -> Option<SessionZid> {
            None
        }

        #[cfg(feature = "listen")]
        fn dialled(&self) -> bool {
            false
        }

        fn end(&self) {
            self.ended.fetch_add(1, Ordering::SeqCst);
        }

        // Its end is counted where it waits for the link, `Self::end`.
        fn tell_end(&self) {}

        fn close_reason(&self) -> Option<CloseReason> {
            None
        }

        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            BuildMessageReading::empty()
        }
    }

    impl FaceWire for ApartWire {
        fn finished(&self) -> bool {
            self.finished
        }

        fn abort(&self) {
            self.aborted.set(self.aborted.get() + 1);
        }

        fn holds_input(&self) -> bool {
            self.holds
        }

        fn owes_write(&self) -> bool {
            self.owes
        }

        fn waits_for_buffer(&self) -> bool {
            false
        }

        fn input_wait(&self) -> Option<WaitOn> {
            None
        }

        fn room_wait(&self) -> Option<WaitOn> {
            None
        }

        fn write_owed_now(&self) {}

        // Its parts owe nothing at its close.
        fn close_turn(&self, _now_us: u64) -> CloseTurn {
            CloseTurn::Ended
        }
    }

    struct ApartFace {
        id: FaceId,
        link: Link<ApartWire, Answer>,
        life: UnicastLink,
    }

    impl FaceRecord for ApartFace {
        type Placed = ApartWire;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Row = ();
        type Told = ();

        fn id(&self, _: &()) -> Option<FaceId> {
            Some(self.id)
        }

        fn link(&self) -> &Link<ApartWire, Answer> {
            &self.link
        }

        fn link_mut(&mut self) -> &mut Link<ApartWire, Answer> {
            &mut self.link
        }

        fn life<'a>(&'a self, _: &'a ()) -> Option<&'a UnicastLink> {
            Some(&self.life)
        }

        fn life_mut<'a>(&'a mut self, _: &'a mut ()) -> Option<&'a mut UnicastLink> {
            Some(&mut self.life)
        }
    }

    /// A face whose link is held as a handle of the record's own kind, not as the link's parts,
    /// is read and ended through that handle alone. Turned red by a supervisor that reads a
    /// face's input or end off a `Wire`'s fields rather than through `FaceWire`.
    #[test]
    fn a_face_whose_link_lies_apart_is_read_and_ended_through_its_handle() {
        let aborted = Rc::new(Cell::new(0));
        let apart = |holds, finished| ApartWire {
            holds,
            owes: false,
            finished,
            aborted: Rc::clone(&aborted),
            ended: alloc::sync::Arc::default(),
        };
        let dial = ApartFace {
            id: 100,
            link: Link::Placed(apart(false, false)),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, ApartFace> =
            Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
        assert!(!faces.holds_input(), "CONTROL: a link that holds no input");
        faces.put_link(0, Link::Placed(apart(true, true)));
        assert!(faces.holds_input(), "the handle's input read");
        let (mut answer, mut dialled) = (None, None);
        let read = faces.read_face(&(), 0, 100, 0, &mut answer, &mut dialled);
        assert!(read.input == LinkInput::Ended, "the handle's end read");
        assert_eq!(aborted.get(), 0, "CONTROL: nothing ended the link yet");
        faces.end_faces(&mut (), true, |_| {});
        assert_eq!(aborted.get(), 1, "the handle ended the link");
    }

    /// An end of the faces that tells no peer aborts each link as one that tells does, and tells
    /// its established session nothing, as zenoh-pico's close writes nothing on its links. The
    /// CONTROL is the end that tells, whose link is told once. Turned red by an end that tells a
    /// link it was asked not to, or one that leaves a link it tells nothing unaborted.
    #[test]
    fn an_end_that_tells_no_peer_aborts_each_link_and_tells_it_nothing() {
        for (tells_peers, told) in [(true, 1), (false, 0)] {
            let aborted = Rc::new(Cell::new(0));
            let ended = alloc::sync::Arc::<core::sync::atomic::AtomicU32>::default();
            let dial = ApartFace {
                id: 100,
                link: Link::Placed(ApartWire {
                    holds: false,
                    owes: false,
                    finished: false,
                    aborted: Rc::clone(&aborted),
                    ended: alloc::sync::Arc::clone(&ended),
                }),
                life: idle_life(),
            };
            let mut faces: Supervised<Net, ApartFace> =
                Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
            faces.end_faces(&mut (), tells_peers, |_| {});
            assert_eq!(aborted.get(), 1, "tells {tells_peers}: the link aborted");
            assert_eq!(
                ended.load(Ordering::SeqCst),
                told,
                "tells {tells_peers}: the ends the link was told"
            );
        }
    }

    /// How long each link of [`DrainWire`] gives its stack again at a turn its stack took bytes
    /// in, in microseconds: past the time the tests' drains take, so no link gives up.
    const DRAIN_WINDOW_US: u64 = 1_000_000;

    /// What a [`DrainWire`] was told and did: its tells, ends and aborts, and the time its
    /// close ended.
    #[derive(Default)]
    struct DrainSeen {
        told: Cell<u32>,
        ended: Cell<u32>,
        aborted: Cell<u32>,
        ended_at_us: Cell<Option<u64>>,
        /// How many turns found the link's place held.
        held_turns: Cell<u32>,
    }

    /// A link that owes its stack bytes at its close, which its stack takes a part of at every
    /// turn until it took the last at `done_at_us` on the end's clock.
    struct DrainWire {
        done_at_us: u64,
        room: Option<WaitOn>,
        /// Until when, on the end's clock, another thread holds the link's place.
        held_until_us: u64,
        seen: Rc<DrainSeen>,
    }

    impl DrainWire {
        /// A link whose stack takes its last byte at `done_at_us`, waited on for room by `room`.
        fn new(done_at_us: u64, room: Option<WaitOn>) -> Self {
            Self {
                done_at_us,
                room,
                held_until_us: 0,
                seen: Rc::default(),
            }
        }

        /// The link, its place held by another thread until `until_us` on the end's clock.
        fn held_until(self, until_us: u64) -> Self {
            Self {
                held_until_us: until_us,
                ..self
            }
        }

        /// What the link was told and did, kept by the test.
        fn seen(&self) -> Rc<DrainSeen> {
            Rc::clone(&self.seen)
        }
    }

    impl FaceSession for DrainWire {
        fn established(&self) -> bool {
            true
        }

        fn node(&self) -> Option<SessionZid> {
            None
        }

        #[cfg(feature = "listen")]
        fn dialled(&self) -> bool {
            false
        }

        fn end(&self) {
            self.seen.ended.set(self.seen.ended.get() + 1);
        }

        fn tell_end(&self) {
            self.seen.told.set(self.seen.told.get() + 1);
        }

        fn close_reason(&self) -> Option<CloseReason> {
            None
        }

        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            BuildMessageReading::empty()
        }
    }

    impl FaceWire for DrainWire {
        fn finished(&self) -> bool {
            false
        }

        fn abort(&self) {
            self.seen.aborted.set(self.seen.aborted.get() + 1);
        }

        fn holds_input(&self) -> bool {
            false
        }

        fn owes_write(&self) -> bool {
            self.seen.ended_at_us.get().is_none()
        }

        fn waits_for_buffer(&self) -> bool {
            false
        }

        fn input_wait(&self) -> Option<WaitOn> {
            self.room
        }

        fn room_wait(&self) -> Option<WaitOn> {
            self.room
        }

        fn write_owed_now(&self) {}

        fn close_turn(&self, now_us: u64) -> CloseTurn {
            if now_us < self.held_until_us {
                self.seen.held_turns.set(self.seen.held_turns.get() + 1);
                return CloseTurn::Held;
            }
            assert_eq!(
                self.seen.told.get(),
                1,
                "a link is told it ends before its close is drained"
            );
            if let Some(at) = self.seen.ended_at_us.get() {
                assert!(at <= now_us);
                return CloseTurn::Ended;
            }
            if now_us >= self.done_at_us {
                self.seen.ended_at_us.set(Some(now_us));
                return CloseTurn::Ended;
            }
            CloseTurn::Owes {
                due_us: now_us + DRAIN_WINDOW_US,
            }
        }
    }

    impl PlacedWire for DrainWire {
        type Wire<'w> = &'w Self;

        fn wire(&self) -> &Self {
            self
        }
    }

    impl LinkCounts for DrainWire {
        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            BuildMessageReading::empty()
        }
    }

    struct DrainFace {
        id: FaceId,
        link: Link<DrainWire, Answer>,
        life: UnicastLink,
    }

    impl FaceRecord for DrainFace {
        type Placed = DrainWire;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Row = ();
        type Told = ();

        fn id(&self, _: &()) -> Option<FaceId> {
            Some(self.id)
        }

        fn link(&self) -> &Link<DrainWire, Answer> {
            &self.link
        }

        fn link_mut(&mut self) -> &mut Link<DrainWire, Answer> {
            &mut self.link
        }

        fn life<'a>(&'a self, _: &'a ()) -> Option<&'a UnicastLink> {
            Some(&self.life)
        }

        fn life_mut<'a>(&'a mut self, _: &'a mut ()) -> Option<&'a mut UnicastLink> {
            Some(&mut self.life)
        }
    }

    /// The waits of a stack each of whose waits finds room after a millisecond of the clock it
    /// moves, and whether every wait it was asked was for room alone.
    #[derive(Default)]
    struct RoomTicks {
        clock_us: alloc::sync::Arc<core::sync::atomic::AtomicU64>,
        waits: AtomicU32,
        input_asked: core::sync::atomic::AtomicBool,
    }

    impl LinkWaits for RoomTicks {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, on: &[LinkWait], timeout_us: u64) {
            self.waits.fetch_add(1, Ordering::SeqCst);
            if on.iter().any(|wait| wait.input || !wait.room) {
                self.input_asked.store(true, Ordering::SeqCst);
            }
            self.clock_us
                .fetch_add(timeout_us.min(LOOK_US), Ordering::SeqCst);
        }

        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
    }

    /// The end tells every link it ends before it waits for any, and drains their closes side by
    /// side: two links whose stacks take their last bytes 30 ms and 50 ms into the end are both
    /// ended when the slower is, at 50 ms of the end's clock and not at the 80 ms of one after the
    /// other, each told once and ended once, and every wait between the turns is for room alone.
    /// Turned red by an end that drains each link before it tells the next (`DrainWire`'s turn
    /// asserts it was told), by one that waits for each link in turn (the clock at 80 ms), or by a
    /// drain that waits on what the peers send.
    #[test]
    fn an_end_drains_its_links_side_by_side_and_waits_for_the_slowest_alone() {
        let slow = DrainWire::new(50_000, Some(WaitOn::Socket(3)));
        let fast = DrainWire::new(30_000, Some(WaitOn::Socket(4)));
        let (slow_seen, fast_seen) = (slow.seen(), fast.seen());
        let dial = DrainFace {
            id: 100,
            link: Link::Placed(slow),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, DrainFace> =
            Supervised::new(Net, dial, 2, 2).expect("the heap holds two waits");
        faces
            .place_face(
                1,
                DrainFace {
                    id: 101,
                    link: Link::Placed(fast),
                    life: idle_life(),
                },
            )
            .unwrap_or_else(|_| panic!("the second place is free"));
        let ticks = RoomTicks::default();
        let clock = alloc::sync::Arc::clone(&ticks.clock_us);
        faces.end_faces_draining(CloseDrain {
            waits: &ticks,
            now_us: &mut || clock.load(Ordering::SeqCst),
            sleep_us: &mut |_| panic!("every link names its room"),
        });
        assert_eq!(
            fast_seen.ended_at_us.get(),
            Some(30_000),
            "the faster link ended when its stack took all"
        );
        assert_eq!(
            slow_seen.ended_at_us.get(),
            Some(50_000),
            "the slower link ended when its stack took all"
        );
        assert_eq!(
            clock.load(Ordering::SeqCst),
            50_000,
            "the end took the slower link's time, not the sum"
        );
        assert_eq!(
            ticks.waits.load(Ordering::SeqCst),
            50,
            "a wait for each millisecond"
        );
        assert!(
            !ticks.input_asked.load(Ordering::SeqCst),
            "every wait was for room alone"
        );
        for seen in [&slow_seen, &fast_seen] {
            assert_eq!(seen.told.get(), 1, "each link told once");
            assert_eq!(seen.ended.get(), 1, "each link ended once");
            assert_eq!(seen.aborted.get(), 1, "each link let go of once");
        }
    }

    /// A drain whose owing link names no wait for its room sleeps a look between its turns, and
    /// makes no wait on the stack. Turned red by a drain that turns again at once (no sleep, and
    /// the clock would never move here), or one that sleeps past the look.
    #[test]
    fn a_drain_of_a_link_that_names_no_room_sleeps_a_look_between_turns() {
        let link = DrainWire::new(3_000, None);
        let seen = link.seen();
        let dial = DrainFace {
            id: 100,
            link: Link::Placed(link),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, DrainFace> =
            Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
        let ticks = RoomTicks::default();
        let clock = alloc::sync::Arc::clone(&ticks.clock_us);
        let slept = Rc::new(core::cell::RefCell::new(Vec::new()));
        faces.end_faces_draining(CloseDrain {
            waits: &ticks,
            now_us: &mut || clock.load(Ordering::SeqCst),
            sleep_us: &mut |us| {
                slept.borrow_mut().push(us);
                clock.fetch_add(us, Ordering::SeqCst);
            },
        });
        assert_eq!(seen.ended_at_us.get(), Some(3_000));
        assert_eq!(seen.ended.get(), 1);
        assert_eq!(
            *slept.borrow(),
            [1_000, 1_000, 1_000],
            "a look of a millisecond each"
        );
        assert_eq!(
            ticks.waits.load(Ordering::SeqCst),
            0,
            "no wait on the stack"
        );
    }

    /// A link whose place another thread holds as the drain begins is looked at again while
    /// another link still owes, and drained beside it once the place comes free: the link held
    /// until 20 ms and done at 30 ms ends at 30 ms, inside the 50 ms the slower link takes. Turned
    /// red by a drain that passes a held link over for good (it would end only at its holder's
    /// close) or waits for it in turn (`LinkSupervisor::drain_closes`).
    #[test]
    fn a_link_whose_place_comes_free_joins_the_drain_while_another_owes() {
        let slow = DrainWire::new(50_000, Some(WaitOn::Socket(3)));
        let held = DrainWire::new(30_000, Some(WaitOn::Socket(4))).held_until(20_000);
        let (slow_seen, held_seen) = (slow.seen(), held.seen());
        let dial = DrainFace {
            id: 100,
            link: Link::Placed(slow),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, DrainFace> =
            Supervised::new(Net, dial, 2, 2).expect("the heap holds two waits");
        faces
            .place_face(
                1,
                DrainFace {
                    id: 101,
                    link: Link::Placed(held),
                    life: idle_life(),
                },
            )
            .unwrap_or_else(|_| panic!("the second place is free"));
        let ticks = RoomTicks::default();
        let clock = alloc::sync::Arc::clone(&ticks.clock_us);
        faces.end_faces_draining(CloseDrain {
            waits: &ticks,
            now_us: &mut || clock.load(Ordering::SeqCst),
            sleep_us: &mut |_| panic!("the slower link names its room"),
        });
        assert_eq!(
            held_seen.held_turns.get(),
            20,
            "a look each millisecond it was held"
        );
        assert_eq!(
            held_seen.ended_at_us.get(),
            Some(30_000),
            "drained once its place came free"
        );
        assert_eq!(slow_seen.ended_at_us.get(), Some(50_000));
        assert_eq!(
            clock.load(Ordering::SeqCst),
            50_000,
            "the slower link's time"
        );
    }

    /// A drain left with links whose places other threads hold, and none it reaches that owes,
    /// ends at once: a holder may wait for the session the end holds, and closes its link whole as
    /// it lets go. Turned red by a drain that waits on a held place (the test's clock never moves,
    /// so it never ends) or sleeps for it.
    #[test]
    fn a_drain_left_with_held_links_alone_ends_at_once() {
        let held = DrainWire::new(3_000, Some(WaitOn::Socket(3))).held_until(u64::MAX);
        let seen = held.seen();
        let dial = DrainFace {
            id: 100,
            link: Link::Placed(held),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, DrainFace> =
            Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
        let ticks = RoomTicks::default();
        let clock = alloc::sync::Arc::clone(&ticks.clock_us);
        faces.end_faces_draining(CloseDrain {
            waits: &ticks,
            now_us: &mut || clock.load(Ordering::SeqCst),
            sleep_us: &mut |_| panic!("nothing reached owes"),
        });
        assert_eq!(
            seen.held_turns.get(),
            1,
            "one turn, which found the place held"
        );
        assert_eq!(ticks.waits.load(Ordering::SeqCst), 0, "no wait");
        assert_eq!(seen.ended_at_us.get(), None, "not drained here");
        assert_eq!(
            seen.ended.get(),
            1,
            "its close left to the end that follows"
        );
    }

    /// A table of one face ends its link by the link's own end, which tells the peer and drains
    /// the close on the link's stream: the link is told nothing apart and no turn of a drain beside
    /// other links is taken, so its close has one path. The CONTROL is the same link in a table
    /// that takes faces, told apart and drained beside the others. Turned red by an end that drains
    /// a table of one face side by side (the tell, the drain's turn that ends the link).
    #[test]
    fn a_table_of_one_face_ends_its_link_by_the_links_own_end() {
        let link = DrainWire::new(3_000, Some(WaitOn::Socket(3)));
        let seen = link.seen();
        let dial = DrainFace {
            id: 100,
            link: Link::Placed(link),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, DrainFace> =
            Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
        assert!(faces.takes_faces(), "CONTROL: a table that takes faces");
        let ticks = RoomTicks::default();
        let clock = alloc::sync::Arc::clone(&ticks.clock_us);
        faces.end_faces_draining(CloseDrain {
            waits: &ticks,
            now_us: &mut || clock.load(Ordering::SeqCst),
            sleep_us: &mut |_| panic!("the link names its room"),
        });
        assert_eq!(seen.told.get(), 1, "CONTROL: told apart");
        assert_eq!(
            seen.ended_at_us.get(),
            Some(3_000),
            "CONTROL: drained beside the others"
        );
        assert_eq!(seen.ended.get(), 1, "CONTROL: ended once");

        let link = DrainWire::new(3_000, Some(WaitOn::Socket(3)));
        let seen = link.seen();
        let dial = DrainFace {
            id: 100,
            link: Link::Placed(link),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, DrainFace, 1> =
            Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
        assert!(
            !faces.takes_faces(),
            "a table of the dial role's face alone"
        );
        let ticks = RoomTicks::default();
        faces.end_faces_draining(CloseDrain {
            waits: &ticks,
            now_us: &mut || 0,
            sleep_us: &mut |_| panic!("no drain sleeps"),
        });
        assert_eq!(
            seen.told.get(),
            0,
            "told nothing apart: its own end tells it"
        );
        assert_eq!(seen.ended_at_us.get(), None, "no turn of a drain beside it");
        assert_eq!(ticks.waits.load(Ordering::SeqCst), 0, "no wait of a drain");
        assert_eq!(seen.ended.get(), 1, "ended once, by its own end");
        assert_eq!(seen.aborted.get(), 1, "let go of once");
    }

    /// The faces owe a write while a face's link owes its stack the rest of a frame, and not once
    /// the link there owes nothing. The CONTROL is the dial role's link before, which owes nothing.
    /// Turned red by a write owed read off anything but the faces' links.
    #[test]
    fn the_faces_owe_a_write_while_a_faces_link_owes_one() {
        let aborted = Rc::new(Cell::new(0));
        let apart = |owes| ApartWire {
            holds: false,
            owes,
            finished: false,
            aborted: Rc::clone(&aborted),
            ended: alloc::sync::Arc::default(),
        };
        let dial = ApartFace {
            id: 100,
            link: Link::Placed(apart(false)),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, ApartFace> =
            Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
        assert!(!faces.owes_write(), "CONTROL: a link that owes nothing");
        faces.put_link(0, Link::Placed(apart(true)));
        assert!(faces.owes_write(), "the link's write owed read");
        faces.put_link(0, Link::Placed(apart(false)));
        assert!(!faces.owes_write(), "a link that owes nothing again");
        faces.end_faces(&mut (), true, |_| {});
    }

    /// The owner of what a confined face's place holds in the tests below: one test's thread.
    struct TestOwner;

    // SAFETY: every value of a `Confined<TestOwner>` kind is made and reached by the one thread
    // of the test that made it.
    unsafe impl crate::sync::ConfinedOwner for TestOwner {
        type PlaceLock = wz_host_sync::Flag;
        type Holders = crate::sync::HeldByOneTask;
    }

    /// A place a flag locks keeps its next change in a plain byte, no atomic: the form of one
    /// thread carries a change out by plain loads and stores, and keeps it all the same for a
    /// change its thread leaves inside its own hold. Turned red by a flag's place given the
    /// host's atomic word (`PlaceNext for Flag`), which does not build here, or by a byte that
    /// loses what is added to it or keeps what is taken.
    #[test]
    fn a_flags_place_keeps_its_next_change_in_a_plain_byte() {
        let next: crate::sync::OneHolderByte = NextOf::<crate::sync::Confined<TestOwner>>::new();
        next.add(NEXT_EMPTY);
        next.add(NEXT_CLOSE);
        assert_eq!(next.get(), NEXT_CARRIED, "both changes kept");
        assert_eq!(next.take(), NEXT_CARRIED, "taken whole");
        assert_eq!(next.get_ordered(), 0, "nothing left after the take");
        next.add(NEXT_ROOM | NEXT_CLOSE);
        assert_eq!(
            next.clear(NEXT_CARRIED),
            NEXT_ROOM | NEXT_CLOSE,
            "the word before"
        );
        assert_eq!(
            next.get(),
            NEXT_ROOM,
            "an ask outlives a take of the changes"
        );
    }

    /// The parts of a face's link in a face's place: its wire, while it holds one, and the count a
    /// test's send adds to.
    struct ApartParts(Option<ApartWire>, Ended);

    // SAFETY: the parts' `Rc` is reached by the thread of the test that made them alone; another
    // thread of a test reaches the parts only to tell their wire an end or to send, which it counts
    // in an atomic. Nothing of them is bound to a thread.
    unsafe impl FaceParts for ApartParts {}

    impl WireParts for ApartParts {
        type Wire = ApartWire;

        #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
        type Count = Ended;

        fn wire(&self) -> Option<&ApartWire> {
            self.0.as_ref()
        }
    }

    /// The parts' send part: the count a test's send adds to.
    impl SendParts for ApartParts {
        type Tx = Ended;

        fn tx(&mut self) -> &mut Ended {
            &mut self.1
        }
    }

    /// The count of the ends a test's link was told.
    type Ended = alloc::sync::Arc<core::sync::atomic::AtomicU32>;

    /// A count a test bumps as a link's session would, read as the messages it counted and as
    /// what its link lost: as many frames, and twice as many messages.
    #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
    impl MessageCount for Ended {
        #[cfg(feature = "resource-snapshot")]
        fn reading(&self) -> BuildMessageReading {
            BuildMessageReading {
                messages: u64::from(self.load(Ordering::SeqCst)),
                ..BuildMessageReading::empty()
            }
        }

        #[cfg(feature = "link-loss-count")]
        fn loss(&self) -> LinkLoss {
            let counted = u64::from(self.load(Ordering::SeqCst));
            LinkLoss {
                frames: counted,
                messages_this_life: counted * 2,
            }
        }
    }

    /// `link-loss-count` — a handle on a face's place reads what its link lost through the
    /// count it keeps, with no lend of the place: while the reading's own thread holds the place,
    /// and once the place was emptied, it reads the link's count; a handle made with no count
    /// reads none. Turned red by a reading made through a lend of the place, which a program
    /// asking while the face is stepped would find held.
    #[cfg(feature = "link-loss-count")]
    #[test]
    fn a_faces_link_loss_is_read_with_no_lend_of_its_place() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        let bare_row = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let unplaced = unsafe { PlacedLink::new(&bare_row, None, None) };
        let bare = unplaced.wire();
        let counted = Ended::default();
        let row = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let placed =
            unsafe { PlacedLink::new(&row, None, None) }.counted_by(Ended::clone(&counted));
        let at = placed.wire();
        counted.store(3, Ordering::SeqCst);
        let lost = |frames: u64| LinkLoss {
            frames,
            messages_this_life: frames * 2,
        };
        assert_eq!(bare.link_loss(), None, "CONTROL: no count kept");
        assert_eq!(at.link_loss(), Some(lost(3)), "the place free");
        let inside = site.lend(|_| at.link_loss());
        assert_eq!(
            inside,
            Some(Some(lost(3))),
            "the place held by the reading's own thread"
        );
        assert!(site.take().is_some());
        counted.store(5, Ordering::SeqCst);
        assert_eq!(at.link_loss(), Some(lost(5)), "the place emptied");
    }

    /// `resource-snapshot` — a handle on a face's place reads what its link counted through the
    /// count it keeps, with no lend of the place: while the place is held, the reading's own
    /// thread's lend included, and once the place was emptied, it reads the link's count, never
    /// nothing; a handle made with no count reads nothing. Turned red by a reading made through a
    /// lend of the place (`SiteWire::message_reading`), which reads nothing in both cases, so a
    /// link let go of then would be retired as having counted nothing.
    #[cfg(feature = "resource-snapshot")]
    #[test]
    fn a_faces_count_is_read_with_no_lend_of_its_place() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        let bare_row = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let unplaced = unsafe { PlacedLink::new(&bare_row, None, None) };
        let bare = unplaced.wire();
        let counted = Ended::default();
        let row = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let placed =
            unsafe { PlacedLink::new(&row, None, None) }.counted_by(Ended::clone(&counted));
        let at = placed.wire();
        counted.store(3, Ordering::SeqCst);
        assert_eq!(bare.message_reading().messages, 0, "CONTROL: no count kept");
        assert_eq!(at.message_reading().messages, 3, "the place free");
        let inside = site.lend(|_| at.message_reading().messages);
        assert_eq!(
            inside,
            Some(3),
            "the place held by the reading's own thread"
        );
        assert!(site.take().is_some());
        counted.store(5, Ordering::SeqCst);
        assert_eq!(at.message_reading().messages, 5, "the place emptied");
    }

    /// A face's place and its link's end, as a test's view reads them ([`SiteRow`]), with how
    /// often a view read the row.
    struct OnSite<'s, K: LockKind> {
        site: &'s FaceSite<K, ApartParts>,
        end: Rc<HeldEnd>,
        reads: Cell<u32>,
    }

    impl<'s, K: LockKind> OnSite<'s, K> {
        /// The row of `site`, its link ended by `end`.
        fn new(site: &'s FaceSite<K, ApartParts>, end: Rc<HeldEnd>) -> Self {
            Self {
                site,
                end,
                reads: Cell::new(0),
            }
        }
    }

    impl<K: LockKind> SiteRow for OnSite<'_, K> {
        type Kind = K;
        type Parts = ApartParts;
        type End = Rc<HeldEnd>;

        fn site(&self) -> &FaceSite<K, ApartParts> {
            self.reads.set(self.reads.get() + 1);
            self.site
        }

        fn end(&self) -> Rc<HeldEnd> {
            self.reads.set(self.reads.get() + 1);
            Rc::clone(&self.end)
        }
    }

    /// Parts holding an established wire that holds input, its aborts counted in `aborted` and
    /// its ends in `ended`.
    fn held_parts(aborted: &Rc<Cell<u32>>, ended: &Ended) -> FaceHeld<ApartParts> {
        sent_parts(aborted, ended, &Ended::default())
    }

    /// [`held_parts`] whose send part is `sent`, the count a test's send adds to.
    fn sent_parts(aborted: &Rc<Cell<u32>>, ended: &Ended, sent: &Ended) -> FaceHeld<ApartParts> {
        let parts = ApartParts(
            Some(ApartWire {
                holds: true,
                owes: false,
                finished: false,
                aborted: Rc::clone(aborted),
                ended: alloc::sync::Arc::clone(ended),
            }),
            alloc::sync::Arc::clone(sent),
        );
        // SAFETY: no handle on a cell of the parts lives outside them.
        unsafe { FaceHeld::gathered(parts) }
    }

    /// Whether the place holds parts, read by a lend of it.
    fn holds_parts<K: LockKind>(site: &FaceSite<K, ApartParts>) -> bool {
        site.lend(|_| ()).is_some()
    }

    /// A close and a let go of the parts are made at once to a free place; left while the place is
    /// held, the calling thread's own lend included, they are made once as it lets go, the close
    /// told through the wire before the parts go, however often each was left; and a change left
    /// to an empty place is not the next link's. Turned red by a change made twice or not at all
    /// (`FaceSite::carry_late`, `FaceSite::leave`), one made while the place is held, or one kept
    /// for the next link.
    #[test]
    fn a_change_left_to_a_held_place_is_made_once_by_its_holder() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        let row = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&row, None, None) };
        let at = placed.wire();
        at.close();
        assert_eq!(
            ended.load(Ordering::SeqCst),
            1,
            "a close made at once to a free place"
        );
        assert!(holds_parts(&site), "CONTROL: a close lets no parts go");
        let inside = site.lend(|held| {
            at.close();
            at.close();
            site.empty_or_next();
            (
                ended.load(Ordering::SeqCst),
                held.lend(|parts| parts.0.is_some()),
            )
        });
        assert_eq!(
            inside,
            Some((1, true)),
            "nothing made while the place is held, its parts whole"
        );
        assert_eq!(
            ended.load(Ordering::SeqCst),
            2,
            "the closes left told once, as the lend let go"
        );
        assert!(
            !holds_parts(&site),
            "the parts let go of as the lend let go"
        );
        assert!(!site.holds_next(), "nothing left after");
        site.empty_or_next();
        at.close();
        assert!(
            !site.holds_next(),
            "a change left to an empty place is let go of"
        );
        let next = Ended::default();
        assert!(site.hold(held_parts(&aborted, &next)).is_none());
        assert!(
            holds_parts(&site),
            "the next link's parts are not let go of"
        );
        assert_eq!(next.load(Ordering::SeqCst), 0, "nor closed");
    }

    /// A change left in the window after a holder looked and before it let go is made by the look
    /// the holder makes as it lets go, through a try of the place, which is free by then; with
    /// nothing left, that look takes no lend. So for a kind of a lock of the value's own, whose
    /// place another thread may hold. Turned red by a look that leaves the change unmade
    /// (`FaceSite::after_let_go` not reaching `FaceSite::carry_after`), one that makes a change
    /// where none was left, or one that leaves the word set.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_change_left_after_the_holder_looked_is_made_as_it_lets_go() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<crate::sync::Shared, ApartParts>::empty();
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        site.after_let_go();
        assert!(holds_parts(&site), "CONTROL: nothing left, nothing made");
        assert_eq!(ended.load(Ordering::SeqCst), 0, "CONTROL: and no close");
        // The leaver's bits, written while the holder had looked and not yet let go.
        site.next.set(NEXT_CLOSE | NEXT_EMPTY);
        site.after_let_go();
        assert_eq!(ended.load(Ordering::SeqCst), 1, "the late close told once");
        assert!(!site.holds_next(), "and nothing left after");
        assert!(!holds_parts(&site), "the parts let go of");
    }

    /// A kind no other thread reaches has no window between a holder's last look and its let go,
    /// so the let go looks at nothing: a change found there waits for the place's next holder,
    /// which makes it as it takes the place, the close told once. CONTROL: a change the holder's
    /// own thread leaves while it holds the place is made before the lend returns. Turned red by
    /// a let go of a one-thread place that tries the place again (`FaceSite::after_let_go`
    /// reaching `FaceSite::carry_after` where `FacePlace::WAITS` is false), or a next holder that
    /// leaves the change unmade.
    #[test]
    fn a_one_thread_place_is_let_go_of_with_no_second_look() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        let inside = site.lend(|_| site.close_or_next());
        assert_eq!(inside, Some(()), "CONTROL: the lend ran");
        assert_eq!(
            ended.load(Ordering::SeqCst),
            1,
            "CONTROL: the close its own thread left made as the lend let go"
        );
        site.next.set(NEXT_CLOSE);
        site.after_let_go();
        assert_eq!(ended.load(Ordering::SeqCst), 1, "the let go made nothing");
        assert!(site.holds_next(), "the change left for the next holder");
        assert_eq!(site.lend(|_| ()), Some(()), "the parts still held");
        assert_eq!(
            ended.load(Ordering::SeqCst),
            2,
            "the next holder made the close as it took the place"
        );
        assert!(!site.holds_next(), "and nothing left after");
    }

    /// A hold for a placing holds the place, empty or not: its try finds a free place and holds it,
    /// and finds the place held inside the calling thread's own lend; the parts a placing puts in
    /// are the ones read once it lets go; a change left before a placing takes the place is made as
    /// it takes it, and a placing's let go of the parts leaves nothing to tell again. So for a kind
    /// no other thread reaches and for a kind of a lock of the value's own. Turned red by a try
    /// that waits for the place or reads a held place as free (`FaceSite::try_hold_for_placing`),
    /// a hold that leaves the change left to the place unmade (`FaceSite::hold_for_placing`), or a
    /// fill or a let go under the hold that misses the place (`SitePlacing`).
    #[test]
    fn a_placing_holds_its_place_and_its_try_finds_a_held_place() {
        a_placing_holds_its_place::<crate::sync::Confined<TestOwner>>();
        #[cfg(any(unix, windows))]
        a_placing_holds_its_place::<crate::sync::Shared>();
    }

    /// [`a_placing_holds_its_place_and_its_try_finds_a_held_place`] on a site of kind `K`.
    fn a_placing_holds_its_place<K: LockKind>() {
        let (aborted, ended, sent) = (Rc::new(Cell::new(0)), Ended::default(), Ended::default());
        let site = FaceSite::<K, ApartParts>::empty();
        {
            let mut placing = site
                .try_hold_for_placing()
                .expect("a free empty place is held");
            assert_eq!(
                site.try_lend(|_| ()),
                Lend::Held,
                "the place held by the placing"
            );
            placing.fill(|| sent_parts(&aborted, &ended, &sent));
        }
        assert_eq!(
            site.try_lend(|held| held.lend(|parts| parts.0.is_some())),
            Lend::Lent(true),
            "the parts the placing put in"
        );
        assert_eq!(
            site.lend(|_| site.try_hold_for_placing().is_none()),
            Some(true),
            "a placing's try inside the place's own lend finds it held"
        );
        // A close left while the place was held, made as a placing takes it.
        site.next.set(NEXT_CLOSE);
        {
            let mut placing = site.hold_for_placing();
            assert_eq!(
                ended.load(Ordering::SeqCst),
                1,
                "the close left told as the placing took the place"
            );
            placing.empty();
        }
        assert!(!holds_parts(&site), "the placing let the parts go");
        assert_eq!(ended.load(Ordering::SeqCst), 1, "and told no close again");
        assert!(!site.holds_next(), "nothing left after");
    }

    /// A place one thread reaches tells an ask its own thread made inside its hold as that hold
    /// lets go, not before, and once: the ask outlives the hold's look at the changes left. Turned
    /// red by a let go of a one-thread place that tells no ask (`FaceSite::let_go` behind the
    /// look's early return), or a take of the changes that takes the ask with them
    /// (`FaceSite::carry_late`).
    #[test]
    fn a_one_thread_place_tells_an_ask_made_inside_its_hold_as_it_lets_go() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        let told = alloc::sync::Arc::new(WakeTally::default());
        site.watch_room(Some(Waker::from(alloc::sync::Arc::clone(&told))));
        let inside = site.lend(|_| {
            assert!(
                matches!(site.try_lend(|_| ()), Lend::Held),
                "CONTROL: a try inside the hold finds the place held"
            );
            site.ask_room();
            site.close_or_next();
            told.0.load(Ordering::SeqCst)
        });
        assert_eq!(inside, Some(0), "nothing told inside the hold");
        assert_eq!(
            ended.load(Ordering::SeqCst),
            1,
            "CONTROL: the close left made"
        );
        assert_eq!(
            told.0.load(Ordering::SeqCst),
            1,
            "told once as the hold let go"
        );
        assert_eq!(site.lend(|_| ()), Some(()));
        assert_eq!(told.0.load(Ordering::SeqCst), 1, "and spent");
    }

    impl LendsSession for ApartWire {
        type Session = Self;

        fn try_session<U: Send>(&self, f: impl FnOnce(&Self) -> U + Send) -> Lend<U> {
            Lend::Lent(f(self))
        }
    }

    /// A send reaches the session of a link whose parts lie in a face's place through a try of
    /// the place: lent while the place is free, held inside the place's own lend, and empty once
    /// the place holds no parts. Turned red by a send that waits for the place or reads a held
    /// place as lent.
    #[test]
    fn a_send_tries_the_place_of_its_link() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let row = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&row, None, None) };
        let at = placed.wire();
        assert_eq!(at.try_session(|wire| wire.holds), Lend::Empty);
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        assert_eq!(at.try_session(|wire| wire.holds), Lend::Lent(true));
        let inside = site.lend(|_| at.try_session(|wire| wire.holds));
        assert_eq!(inside, Some(Lend::Held));
    }

    /// A send held as a value reaches the parts' send part and holds the place until it drops; a
    /// let go of the parts left meanwhile is made as it drops, and no send reaches them after. A
    /// let go left before a send takes the place is made as it takes it, so the send writes
    /// nothing. Turned red by a held send that leaves a change unmade or makes it while it holds
    /// the parts (`SiteSend`'s drop), a hold that leaves the place free, or a send that reaches
    /// parts left to be let go of (`FaceSite::hold_send`, `FaceSite::try_hold_send`).
    #[test]
    fn a_send_held_as_a_value_makes_what_was_left_as_it_drops() {
        let (aborted, ended, sent) = (Rc::new(Cell::new(0)), Ended::default(), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        // SAFETY: the test keeps no handle of the parts past a send.
        assert!(
            unsafe { site.hold_send() }.is_none(),
            "an empty place holds no send"
        );
        assert!(site.hold(sent_parts(&aborted, &ended, &sent)).is_none());
        {
            // SAFETY: as above.
            let mut send = unsafe { site.hold_send() }.expect("a free place is held");
            send.tx()
                .expect("the held parts' send part")
                .fetch_add(10, Ordering::SeqCst);
            site.empty_or_next();
            assert_eq!(
                site.try_lend(|_| ()),
                Lend::Held,
                "the place held meanwhile"
            );
            assert!(
                send.tx().is_some(),
                "the parts whole while the send holds them"
            );
        }
        assert!(
            !holds_parts(&site),
            "the parts let go of as the send let go"
        );
        // SAFETY: as above.
        assert!(
            unsafe { site.hold_send() }.is_none(),
            "and no send reaches them after"
        );
        assert!(site.hold(sent_parts(&aborted, &ended, &sent)).is_none());
        // A let go left while another held the place, made by the next to take it.
        site.next.set(NEXT_EMPTY);
        // SAFETY: as above.
        assert!(
            matches!(unsafe { site.try_hold_send() }, Lend::Empty),
            "a send that takes a place left to be let go of reaches no parts"
        );
        assert_eq!(sent.load(Ordering::SeqCst), 10, "and writes nothing");
    }

    /// A link whose parts lie in a face's place is read off the facts its read told the place, with
    /// no lend of the place, and its end through the end it was made with; an empty place, and a
    /// place given a link or emptied of one, reads as a quiet link that names no node and no
    /// Close, and keeps no close owed to it. Turned red by a handle that reads a fact off the
    /// parts' wire (the wire here holds input and is established, and the read told nothing
    /// yet), by facts that outlive the place's link (`FaceSite::hold` or `FaceSite::take` with
    /// no clear), by a close owed to an empty place told to the link held after, or by a close
    /// made inside the place's own lend that is not owed to that lend.
    #[test]
    fn a_link_in_a_faces_place_is_read_off_the_facts_its_read_told() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let end = Rc::new(HeldEnd::default());
        let row = OnSite::new(&site, Rc::clone(&end));
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&row, Some(WaitOn::Socket(3)), None) };
        let at = placed.wire();
        assert!(!at.holds_input(), "an empty place reads as no input");
        assert!(!at.established(), "and as no link established");
        at.close();
        assert!(
            matches!(at.input_wait(), Some(WaitOn::Socket(3))),
            "the wait the handle was made with"
        );
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        assert!(
            !at.holds_input(),
            "a link its read told nothing of holds no input, whatever its wire holds"
        );
        assert!(!at.established(), "and is not established");
        let node = SessionZid::from_array([7, 1]);
        site.facts().tell(ReadFacts {
            established: true,
            holds_input: true,
            waits_for_buffer: false,
            waits_for_room: false,
            reads_stopped: false,
            close_word: CloseReason::word_of(Some(CloseReason::Expired)),
        });
        site.facts().tell_node(&node, false);
        assert!(at.holds_input(), "the input the read told");
        assert!(at.established(), "the establishment the read told");
        assert_eq!(at.close_reason(), Some(CloseReason::Expired));
        assert!(at.node() == Some(node), "the node the read told");
        assert!(site.lend(|_| ()).is_some());
        assert_eq!(
            ended.load(Ordering::SeqCst),
            0,
            "no close kept for an empty place"
        );
        at.close();
        assert_eq!(
            ended.load(Ordering::SeqCst),
            1,
            "a close told through a free place"
        );
        let inside = site.lend(|_| {
            at.close();
            (
                at.holds_input(),
                at.node() == Some(node),
                ended.load(Ordering::SeqCst),
            )
        });
        assert_eq!(
            inside,
            Some((true, true, 1)),
            "a read inside the place's own lend reads the facts told, and its close is owed"
        );
        assert_eq!(
            ended.load(Ordering::SeqCst),
            2,
            "the close owed inside the lend told as it let go"
        );
        assert!(!at.finished(), "CONTROL: a link whose session runs");
        end.finished.set(true);
        assert!(at.finished(), "the end read with no lend");
        at.abort();
        assert!(end.aborted.get(), "the abort reached the end");
        assert_eq!(aborted.get(), 0, "and not the parts' wire");
        assert!(site.take().is_some());
        assert!(!at.holds_input(), "a place emptied reads as no input");
        assert!(!at.established(), "and as no link established");
        assert!(at.node().is_none(), "naming no node");
        assert_eq!(at.close_reason(), None, "and no Close");
    }

    /// A link's look reads the first of its facts in the order a wait takes them, and through a
    /// face's place reads them off the facts its read told and the place's counts of the writes
    /// left owed, inside the place's own lend too. Turned red by a look that reads an owed write
    /// ahead of held input (`FaceWire::look`), or a handle's look that reads the parts' wire or
    /// tries the place (`SiteWire::look`).
    #[test]
    fn a_links_look_reads_its_first_fact_off_its_places_facts() {
        let wire = |holds, owes| ApartWire {
            holds,
            owes,
            finished: false,
            aborted: Rc::new(Cell::new(0)),
            ended: Ended::default(),
        };
        assert_eq!(wire(true, true).look(), WireLook::HoldsInput);
        assert_eq!(wire(false, true).look(), WireLook::OwesWrite);
        assert_eq!(wire(false, false).look(), WireLook::Quiet);
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let row = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&row, None, None) };
        let at = placed.wire();
        assert_eq!(at.look(), WireLook::Quiet, "an empty place looks quiet");
        let parts = ApartParts(Some(wire(true, true)), Ended::default());
        // SAFETY: no handle on a cell of the parts lives outside them.
        assert!(site.hold(unsafe { FaceHeld::gathered(parts) }).is_none());
        assert_eq!(
            at.look(),
            WireLook::Quiet,
            "a link its read told nothing of looks quiet, whatever its wire says"
        );
        let facts = site.facts();
        facts.wrote(facts.write_mark(), true);
        assert_eq!(at.look(), WireLook::OwesWrite, "a write left owed");
        assert_eq!(
            site.lend(|_| at.look()),
            Some(WireLook::OwesWrite),
            "looked at inside the place's own lend too"
        );
        facts.tell(ReadFacts {
            waits_for_buffer: true,
            ..ReadFacts::default()
        });
        assert_eq!(
            at.look(),
            WireLook::WaitsForBuffer,
            "a wait for a buffer ahead of an owed write"
        );
        facts.tell(ReadFacts {
            holds_input: true,
            waits_for_buffer: true,
            ..ReadFacts::default()
        });
        assert_eq!(at.look(), WireLook::HoldsInput, "held input ahead of both");
        facts.tell(ReadFacts {
            waits_for_room: true,
            ..ReadFacts::default()
        });
        assert_eq!(
            at.look(),
            WireLook::WaitsForRoom,
            "a reader owing answers ahead of an owed write"
        );
        facts.tell(ReadFacts {
            waits_for_room: true,
            reads_stopped: true,
            ..ReadFacts::default()
        });
        assert_eq!(
            at.look(),
            WireLook::StoppedForRoom,
            "a read stopped for room ahead of a reader owing answers"
        );
        facts.tell(ReadFacts {
            waits_for_buffer: true,
            waits_for_room: true,
            ..ReadFacts::default()
        });
        assert_eq!(
            at.look(),
            WireLook::WaitsForBuffer,
            "a wait for a buffer ahead of a wait for room"
        );
        facts.wrote(facts.write_mark(), false);
        facts.tell(ReadFacts::default());
        assert_eq!(
            at.look(),
            WireLook::Quiet,
            "the owed write drained, and nothing held"
        );
    }

    /// Every fact a read tells is read back as it was told, each Close by the session's own word
    /// of it and read as the reason that word names, and a word told over another replaces it
    /// whole. Turned red by a word that shares a bit between two facts, or a Close word cut or
    /// moved in the read's word.
    #[test]
    fn a_reads_word_holds_every_fact_it_was_told() {
        let facts = SiteFacts::new();
        assert_eq!(facts.read(), ReadFacts::default(), "CONTROL: nothing told");
        assert_eq!(facts.read().close_reason(), None, "CONTROL: no Close told");
        // Every word the session gives a reason, and none.
        for close_word in 0..=8u64 {
            let reason = CloseReason::of_word(close_word);
            assert_eq!(reason.is_some(), close_word != 0, "word {close_word}");
            for bits in 0..32u32 {
                let told = ReadFacts {
                    established: bits & 1 != 0,
                    holds_input: bits & 2 != 0,
                    waits_for_buffer: bits & 4 != 0,
                    waits_for_room: bits & 8 != 0,
                    reads_stopped: bits & 16 != 0,
                    close_word,
                };
                facts.tell(told);
                assert_eq!(facts.read(), told);
                assert_eq!(facts.read().close_reason(), reason, "{reason:?}");
            }
        }
        facts.tell(ReadFacts::default());
        assert_eq!(
            facts.read(),
            ReadFacts::default(),
            "a word told over another"
        );
    }

    /// A step that took no unit of its link's input leaves no input to read at once, and changes
    /// nothing else; a step that took one leaves the facts as the link tells them.
    ///
    /// # Control
    ///
    /// A step that took a unit keeps the input the link holds. An `after_step` that kept
    /// `holds_input` whatever the step took reds the second assertion.
    #[test]
    fn a_step_that_took_nothing_leaves_no_input_to_read_at_once() {
        let told = ReadFacts {
            established: true,
            holds_input: true,
            waits_for_buffer: true,
            waits_for_room: true,
            reads_stopped: true,
            close_word: CloseReason::word_of(Some(CloseReason::Generic)),
        };
        assert_eq!(
            told.after_step(true),
            told,
            "CONTROL: a step that took a unit"
        );
        assert_eq!(
            told.after_step(false),
            ReadFacts {
                holds_input: false,
                ..told
            },
            "no input to read at once"
        );
    }

    /// Parts that count their drops in `dropped`, named by `number`.
    struct NumberedParts {
        number: u32,
        dropped: Ended,
    }

    impl Drop for NumberedParts {
        fn drop(&mut self) {
            self.dropped.fetch_add(1, Ordering::SeqCst);
        }
    }

    // SAFETY: the parts hold an atomic count and a number, nothing bound to a thread.
    unsafe impl FaceParts for NumberedParts {}

    impl WireParts for NumberedParts {
        type Wire = ApartWire;

        #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
        type Count = Ended;

        fn wire(&self) -> Option<&ApartWire> {
            None
        }
    }

    /// The parts numbered `number`, counting their drops in `dropped`, made as a placement makes
    /// them.
    fn numbered(number: u32, dropped: &Ended) -> impl FnOnce() -> FaceHeld<NumberedParts> {
        let dropped = Ended::clone(dropped);
        move || FaceHeld::gather(move || NumberedParts { number, dropped })
    }

    /// Parts a placing makes in the place are the ones read from it, and the parts it held before
    /// go once, as the parts placed go once the place is emptied; the facts the read told of the
    /// last link go with it. Turned red by `SitePlacing::fill` that leaves the last parts in the
    /// place, drops them twice or not at all, or keeps the last link's facts.
    #[test]
    fn parts_made_in_the_place_retire_the_last_once_and_are_the_ones_read() {
        let (first, second) = (Ended::default(), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, NumberedParts>::empty();
        let number =
            |site: &FaceSite<_, NumberedParts>| site.lend(|held| held.lend(|parts| parts.number));
        assert_eq!(number(&site), None, "CONTROL: an empty place lends nothing");

        site.hold_for_placing().fill(numbered(1, &first));
        assert_eq!(number(&site), Some(1), "the parts made in the place");
        assert_eq!(first.load(Ordering::SeqCst), 0, "placed, not dropped");
        site.facts()
            .tell_node(&SessionZid::from_array([1; 16]), false);

        site.hold_for_placing().fill(numbered(2, &second));
        assert_eq!(number(&site), Some(2), "the next parts are the ones read");
        assert_eq!(first.load(Ordering::SeqCst), 1, "the last parts went once");
        assert_eq!(second.load(Ordering::SeqCst), 0);
        assert!(site.facts().node().is_none(), "the last link's node went");

        drop(site.take());
        assert_eq!(
            second.load(Ordering::SeqCst),
            1,
            "emptied, the parts go once"
        );
        assert_eq!(
            first.load(Ordering::SeqCst),
            1,
            "and the last ones not again"
        );
    }

    /// What a part's drop found when it tried the place it lay in.
    const FOUND_HELD: u32 = 1;
    const FOUND_EMPTY: u32 = 2;
    const FOUND_LENT: u32 = 3;

    /// The site of the test below, whose parts try it.
    type TryingSite = FaceSite<crate::sync::Confined<TestOwner>, TryingParts>;

    /// Parts whose drop tries the place they lay in and records what it found: a re-entry of the
    /// place from inside the drop of its own parts.
    struct TryingParts {
        site: *const TryingSite,
        found: Ended,
    }

    impl Drop for TryingParts {
        fn drop(&mut self) {
            // SAFETY: the site outlives its parts, in the test's frame.
            let site = unsafe { &*self.site };
            let found = match site.try_lend(|_| ()) {
                Lend::Held => FOUND_HELD,
                Lend::Empty => FOUND_EMPTY,
                Lend::Lent(()) => FOUND_LENT,
            };
            self.found.store(found, Ordering::SeqCst);
        }
    }

    // SAFETY: the parts hold a pointer to a site of the test's one thread and an atomic count.
    unsafe impl FaceParts for TryingParts {}

    impl WireParts for TryingParts {
        type Wire = ApartWire;

        #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
        type Count = Ended;

        fn wire(&self) -> Option<&ApartWire> {
            None
        }
    }

    /// Parts dropped where they lie find their place held if their drop tries it: the drop is a
    /// lend of the place, so a part that reached the place from its own drop is refused rather
    /// than handed the parts being dropped. The place is empty after, and its facts gone.
    /// CONTROL: parts taken out of the place and dropped after find it empty, as the drop of a
    /// value moved out does. So for a let go at once (`FaceSite::empty_or_next`) and one under a
    /// placing's hold (`SitePlacing::empty`). Turned red by either dropping the parts under an
    /// unmarked hold of the place (the try lent the parts it is dropping) or leaving them.
    #[test]
    fn parts_dropped_in_place_find_their_place_held() {
        let site = TryingSite::empty();
        let trying = |found: &Ended| {
            let parts = TryingParts {
                site: &site,
                found: Ended::clone(found),
            };
            // SAFETY: the parts hold no handle on a cell of a link.
            unsafe { FaceHeld::gathered(parts) }
        };

        let in_place = Ended::default();
        assert!(site.hold(trying(&in_place)).is_none());
        site.facts()
            .tell_node(&SessionZid::from_array([4; 16]), false);
        site.empty_or_next();
        assert_eq!(
            in_place.load(Ordering::SeqCst),
            FOUND_HELD,
            "the drop found it held"
        );
        assert!(site.take().is_none(), "the place is empty after");
        assert!(
            site.facts().node().is_none(),
            "the link's facts went with it"
        );

        let placed = Ended::default();
        assert!(site.hold(trying(&placed)).is_none());
        site.hold_for_placing().empty();
        assert_eq!(
            placed.load(Ordering::SeqCst),
            FOUND_HELD,
            "the drop under a placing found it held"
        );
        assert!(site.take().is_none(), "the place is empty after");

        let moved = Ended::default();
        assert!(site.hold(trying(&moved)).is_none());
        drop(site.take());
        assert_eq!(
            moved.load(Ordering::SeqCst),
            FOUND_EMPTY,
            "CONTROL: parts moved out and dropped after find the place empty"
        );
    }

    /// A link's node is read once its read told it, and as none once the place is given another
    /// link or emptied, until the read tells that link's. Turned red by a clear that leaves the
    /// node (`SiteFacts::clear`), or a node read off words a change left half written.
    #[test]
    fn a_links_node_is_read_once_told_and_goes_with_its_link() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let (first, second) = (
            SessionZid::from_array([1; 16]),
            SessionZid::from_array([9, 8, 7]),
        );
        assert!(site.facts().node().is_none(), "CONTROL: none told");
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        site.facts().tell_node(&first, false);
        assert!(site.facts().node() == Some(first), "the node told");
        assert!(site.hold(held_parts(&aborted, &ended)).is_some());
        assert!(site.facts().node().is_none(), "a new link names none yet");
        site.facts().tell_node(&second, false);
        assert!(site.facts().node() == Some(second), "the new link's node");
        assert!(site.take().is_some());
        assert!(site.facts().node().is_none(), "an emptied place names none");
    }

    /// A send that leaves its link owing a write tells the place's facts so as it lets go, and one
    /// that leaves nothing owed tells them that what was owed as it began was drained. Turned red
    /// by a send's drop that tells nothing (`FaceSite::tell_written` left out of `SiteSend`'s
    /// drop), or a link given to the place that keeps the last link's debt.
    #[test]
    fn a_send_tells_its_place_what_it_left_owed_as_it_lets_go() {
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let owing = |owes| {
            let parts = ApartParts(
                Some(ApartWire {
                    holds: false,
                    owes,
                    finished: false,
                    aborted: Rc::new(Cell::new(0)),
                    ended: Ended::default(),
                }),
                Ended::default(),
            );
            // SAFETY: no handle on a cell of the parts lives outside them.
            unsafe { FaceHeld::gathered(parts) }
        };
        assert!(site.hold(owing(true)).is_none());
        assert!(
            !site.facts().owes_write(),
            "CONTROL: a link given to the place owes nothing yet"
        );
        {
            // SAFETY: the test keeps no handle of the parts past the send.
            let _send = unsafe { site.hold_send() }.expect("a free place is held");
        }
        assert!(site.facts().owes_write(), "the write the send left owed");
        assert!(site.hold(owing(false)).is_some());
        assert!(
            !site.facts().owes_write(),
            "a new link owes nothing of the last"
        );
        site.facts().wrote(site.facts().write_mark(), true);
        {
            // SAFETY: as above.
            let _send = unsafe { site.hold_send() }.expect("a free place is held");
        }
        assert!(
            !site.facts().owes_write(),
            "a send that left nothing owed drained what was owed as it began"
        );
    }

    /// A close made by the place's holder tells the place's facts what it left owed on the link, as
    /// a send does, since a close writes the link. Turned red by a close that tells nothing
    /// (`close_held`).
    #[test]
    fn a_close_made_by_the_holder_tells_its_place_what_it_left_owed() {
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let parts = ApartParts(
            Some(ApartWire {
                holds: false,
                owes: true,
                finished: false,
                aborted: Rc::new(Cell::new(0)),
                ended: Ended::default(),
            }),
            Ended::default(),
        );
        // SAFETY: no handle on a cell of the parts lives outside them.
        assert!(site.hold(unsafe { FaceHeld::gathered(parts) }).is_none());
        assert!(site.lend(|_| ()).is_some());
        assert!(
            !site.facts().owes_write(),
            "CONTROL: a lend that closes nothing tells nothing"
        );
        let row = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&row, None, None) };
        let at = placed.wire();
        at.close();
        assert!(
            site.facts().owes_write(),
            "the close made at once left the link owing"
        );
    }

    /// A link whose send half another holder has while `sending` holds it, owing nothing of its
    /// own: answered as a stream link answers a half held elsewhere (`stream_link`).
    struct Sending {
        sending: Rc<Cell<bool>>,
    }

    impl SessionDatagramLink for Sending {
        fn service(&self) {}

        fn recv_with(&self, _f: &mut dyn FnMut(&[u8])) -> bool {
            false
        }

        fn owes_write(&self) -> bool {
            self.sending.get()
        }

        fn owes_write_if_free(&self) -> Option<bool> {
            (!self.sending.get()).then_some(false)
        }
    }

    /// The read's tell of what its step left, made while a send under the place holds the link's
    /// send half, counts no write: once the send lets go having left nothing owed, the place owes
    /// nothing. CONTROL: the link's answer to a wait, told as a write left owed, outlives that
    /// send's drain, which drains only to the mark it took as it began. Turned red by a read that
    /// tells the answer a wait reads (`SiteFacts::read_wrote` telling `owes_write`): the face then
    /// looks owing after every byte left, and its read waits for room it has and steps a link that
    /// brought nothing, again at each step that finds a send under way, a blocking put made with
    /// nothing of the session held being one each round trip.
    #[test]
    fn a_read_told_while_a_send_holds_the_link_leaves_nothing_owed() {
        let sending = Rc::new(Cell::new(false));
        let (_owner, link) = owning(
            Sending {
                sending: Rc::clone(&sending),
            },
            (),
        );
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let parts = ApartParts(
            Some(ApartWire {
                holds: false,
                owes: false,
                finished: false,
                aborted: Rc::new(Cell::new(0)),
                ended: Ended::default(),
            }),
            Ended::default(),
        );
        // SAFETY: no handle on a cell of the parts lives outside them.
        assert!(site.hold(unsafe { FaceHeld::gathered(parts) }).is_none());
        let facts = site.facts();
        // The read's step, begun while a send holds the place and writes the link, tells as the
        // send writes, and the send lets go having written every byte.
        let read_through = |tell: &dyn Fn(WriteMark)| {
            // SAFETY: the test keeps no handle of the parts past the send.
            let send = unsafe { site.hold_send() }.expect("a free place is held");
            sending.set(true);
            tell(facts.write_mark());
            sending.set(false);
            drop(send);
        };
        read_through(&|mark: WriteMark| facts.wrote(mark, link.owes_write()));
        assert!(
            facts.owes_write(),
            "CONTROL: a held half told as a write left owed outlives the send"
        );
        facts.wrote(facts.write_mark(), false);
        assert!(!facts.owes_write(), "CONTROL: a later drain clears it");
        read_through(&|mark: WriteMark| facts.read_wrote(mark, &link));
        assert!(
            !facts.owes_write(),
            "the read told nothing of a write the send made"
        );
        facts.read_wrote(facts.write_mark(), &link);
        assert!(
            !facts.owes_write(),
            "CONTROL: a free half tells it owes none"
        );
    }

    /// A write left owed while a drain is under way stays owed once the drain ends, and a drain
    /// begun after it clears it: the counts keep a write that a single flag would lose to the
    /// drain's clear. Turned red by a drain that sets the count it reads as it ends rather than
    /// as it began, or a write left owed that does not move its count.
    #[test]
    fn a_write_left_owed_during_a_drain_stays_owed() {
        let facts = SiteFacts::new();
        let drain = facts.write_mark();
        facts.wrote(facts.write_mark(), true);
        facts.wrote(drain, false);
        assert!(
            facts.owes_write(),
            "the write left owed after the drain began"
        );
        let later = facts.write_mark();
        facts.wrote(later, false);
        assert!(!facts.owes_write(), "a drain begun after it");
    }

    /// A second teller of a link's read facts while one is in fails a debug build: the facts have
    /// one writer, the holder of the face's read. Turned red by a tell that does not go through
    /// the one teller (`SiteFacts::one_teller`).
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "told by the holder of its read alone")]
    fn a_second_teller_of_a_links_facts_fails_a_debug_build() {
        let facts = SiteFacts::new();
        let _first = facts.one_teller();
        facts.tell(ReadFacts::default());
    }

    /// A drain told to a count the link's writes never reached fails a debug build: a mark is
    /// read off its own site's count. Turned red by a `SiteFacts::wrote` that stores any mark.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "a count its own site's writes reached")]
    fn a_drain_to_a_count_never_written_fails_a_debug_build() {
        let facts = SiteFacts::new();
        facts.wrote(WriteMark(5), false);
    }

    /// A link reaches the node its read told, compared where its words lie: the same zid, and the
    /// same zid written with the zeros the wire trims, but no other zid, none before the node is
    /// told and none once the place is cleared. Turned red by a compare that reads a node not told,
    /// or that tells two zids apart by their trailing zeros, which `same_zid` does not.
    #[test]
    fn a_link_reaches_the_node_its_read_told_and_no_other() {
        let facts = SiteFacts::new();
        let node = SessionZid::new(&[7, 1]).expect("a zid");
        assert!(!facts.reaches(node.as_slice()), "no node told yet");
        facts.tell_node(&node, false);
        assert!(facts.reaches(node.as_slice()), "the node told");
        assert!(
            facts.reaches(&[7, 1, 0, 0]),
            "the same zid with the zeros the wire trims"
        );
        assert!(!facts.reaches(&[7, 2]), "another zid");
        assert!(!facts.reaches(&[7]), "a zid that is a prefix of the node's");
        assert!(!facts.reaches(&[1; ZID_MAX + 1]), "longer than a zid");
        facts.clear();
        assert!(
            !facts.reaches(node.as_slice()),
            "a cleared place names no node"
        );
    }

    /// A link's node told twice fails a debug build: it is told once for each link the place is
    /// given. Turned red by a `SiteFacts::tell_node` that writes over a node told.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "a link's node is told once")]
    fn a_links_node_told_twice_fails_a_debug_build() {
        let facts = SiteFacts::new();
        let node = SessionZid::from_array([3]);
        facts.tell_node(&node, false);
        facts.tell_node(&node, false);
    }

    /// A face whose link lies in a face's place, kept by the supervisor.
    #[cfg(any(unix, windows))]
    struct SiteFace {
        id: FaceId,
        link: Link<PlacedLink<SiteFaceRow>, Answer>,
        life: UnicastLink,
    }

    /// The row a [`SiteFace`]'s link is placed from, its place and its link's end: the engine's
    /// row, which outlives the records that keep a handle on it.
    #[cfg(any(unix, windows))]
    type SiteFaceRow = OnSite<'static, crate::sync::Shared>;

    /// A row of a [`SiteFace`] that lives as long as the test's records, its place holding
    /// `parts` and its link ended by `end`.
    #[cfg(any(unix, windows))]
    fn site_face_row(
        parts: Option<FaceHeld<ApartParts>>,
        end: &Rc<HeldEnd>,
    ) -> &'static SiteFaceRow {
        let site: &'static FaceSite<crate::sync::Shared, ApartParts> =
            Box::leak(Box::new(FaceSite::empty()));
        if let Some(parts) = parts {
            assert!(site.hold(parts).is_none(), "an empty place takes the parts");
        }
        Box::leak(Box::new(OnSite::new(site, Rc::clone(end))))
    }

    /// The link a [`SiteFace`]'s record keeps, placed from `row`.
    #[cfg(any(unix, windows))]
    fn placed_from(row: &'static SiteFaceRow) -> Link<PlacedLink<SiteFaceRow>, Answer> {
        // SAFETY: the row is never let go of, so it outlives every read of the link.
        Link::Placed(unsafe { PlacedLink::new(row, None, None) })
    }

    #[cfg(any(unix, windows))]
    impl FaceRecord for SiteFace {
        type Placed = PlacedLink<SiteFaceRow>;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Row = ();
        type Told = ();

        fn id(&self, _: &()) -> Option<FaceId> {
            Some(self.id)
        }

        fn link(&self) -> &Link<Self::Placed, Answer> {
            &self.link
        }

        fn link_mut(&mut self) -> &mut Link<Self::Placed, Answer> {
            &mut self.link
        }

        fn life<'a>(&'a self, _: &'a ()) -> Option<&'a UnicastLink> {
            Some(&self.life)
        }

        fn life_mut<'a>(&'a mut self, _: &'a mut ()) -> Option<&'a mut UnicastLink> {
            Some(&mut self.life)
        }
    }

    /// A link placed again at a face's place is read through the row it was placed from, and the
    /// row of the link let go of before it is read no more: the record keeps one handle, its own
    /// link's. CONTROL: the first row is read while its link is placed. Turned red by a record
    /// that keeps the first link's handle past `put_link` (the walk then reads the first row and
    /// aborts its end), or by a walk that reads a link its record let go of.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_link_placed_again_reads_its_own_row_and_not_the_last() {
        let (first_end, second_end) = (Rc::new(HeldEnd::default()), Rc::new(HeldEnd::default()));
        let first = site_face_row(None, &first_end);
        let second = site_face_row(None, &second_end);
        let dial = SiteFace {
            id: 100,
            link: placed_from(first),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, SiteFace> =
            Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
        let face = faces.face(0).expect("the dial role's face");
        let wire = face.link().wire().expect("a link is placed");
        assert!(
            Rc::ptr_eq(&wire.end(), &first_end),
            "CONTROL: the first link reads its row"
        );
        faces.put_link(0, Link::Idle);
        let first_reads = first.reads.get();
        faces.put_link(0, placed_from(second));
        faces.end_faces(&mut (), true, |_| {});
        assert!(second_end.aborted.get(), "the link placed again is ended");
        assert!(
            !first_end.aborted.get(),
            "the link let go of is not ended again"
        );
        assert_eq!(
            first.reads.get(),
            first_reads,
            "the row of the link let go of is read no more"
        );
    }

    /// A reach of a face to change it is counted, and a look at one is not: what a session that
    /// left its links settled compares to move them again. A supervisor with no port has none to
    /// ask. Turned red by a mutable reach that counts nothing (`face_mut`, `put_link`,
    /// `places_mut`), or a look that counts one (`face`, `faces`).
    #[test]
    fn a_change_of_a_face_is_counted_and_a_look_is_not() {
        let mut faces = supervisor(Link::Idle, 2);
        assert!(!faces.ports_to_ask(), "no port, none to ask");
        assert!(!faces.listens(), "no port is listened on");
        let before = faces.moves();
        assert!(faces.face(0).is_some());
        assert_eq!(faces.faces().count(), 1);
        assert_eq!(faces.moves(), before, "a look changes nothing");
        faces.put_link(0, Link::Idle);
        let put = faces.moves();
        assert_ne!(put, before, "a link put in is a change");
        assert!(faces.face_mut(0).is_some());
        let reached = faces.moves();
        assert_ne!(reached, put, "a reach to change a face is a change");
        let Supervised { links, table, .. } = &mut faces;
        assert!(FacePlaces::face(links.places_mut(table), 0).is_some());
        assert_ne!(
            faces.moves(),
            reached,
            "a reach of the table to change its faces is a change"
        );
    }

    /// `resource-snapshot` — the reading of a session's links never falls: a link counts from when
    /// it is put in, its handshake included, and what it counted stays once it is let go of (put
    /// over, its face dropped, the links ended), read no more after that. Turned red by a reading
    /// of the links held alone (a retire left out of `put_link`, `drop_face` or `end_faces`), by
    /// a link let go of still read, or by a retire at a drop that was refused.
    #[cfg(feature = "resource-snapshot")]
    #[test]
    fn the_message_reading_keeps_what_the_links_let_go_of_had_counted() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let counting = |messages: u64| {
            let session = session(true, None);
            session.messages.set(messages);
            let counter = Rc::clone(&session.messages);
            (Link::Placed(wire(&local, session, false, false)), counter)
        };
        let mut faces = supervisor(Link::Idle, 2);
        assert_eq!(
            faces.message_reading().messages,
            0,
            "no link, nothing counted"
        );

        let (first, first_count) = counting(3);
        faces.put_link(0, first);
        assert_eq!(faces.message_reading().messages, 3, "a link put in counts");
        first_count.set(5);
        assert_eq!(faces.message_reading().messages, 5, "read as it counts");

        faces.put_link(0, Link::Idle);
        assert_eq!(
            faces.message_reading().messages,
            5,
            "what a link let go of counted stays"
        );
        first_count.set(9);
        assert_eq!(
            faces.message_reading().messages,
            5,
            "and the link is read no more"
        );

        let (second, _) = counting(2);
        faces.put_link(0, second);
        let (taken, _) = counting(4);
        let taken = TestFace {
            id: 1,
            link: taken,
            life: idle_life(),
        };
        assert!(faces.place_face(1, taken).is_ok());
        assert_eq!(faces.message_reading().messages, 11);
        assert_eq!(faces.drop_face(&(), 1), Some(1));
        assert_eq!(
            faces.message_reading().messages,
            11,
            "a dropped face's link stays counted"
        );
        assert_eq!(
            faces.drop_face(&(), 0),
            None,
            "CONTROL: the dial role's face is never dropped"
        );
        assert_eq!(
            faces.message_reading().messages,
            11,
            "so its link is not retired beside being held"
        );

        faces.end_faces(&mut (), true, |_| {});
        assert!(faces.faces().all(|face| face.link().placed().is_none()));
        assert_eq!(
            faces.message_reading().messages,
            11,
            "the links ended stay counted"
        );
    }

    /// The links' generation moves at each change of a face's link and of the faces held, and at
    /// nothing else: not at a reach of a face to change what the session keeps of it, nor at the
    /// read of a face each step makes. Turned red by a generation that moves at `face_mut`,
    /// `faces_mut` or `read_face`, or one that stays at `put_link`, `establish`, `place_face`,
    /// `drop_face` or `end_faces`.
    #[test]
    fn the_links_generation_moves_at_a_change_of_a_link_alone() {
        let mut faces = supervisor(Link::Idle, 2);
        let start = faces.generation();
        assert!(faces.face_mut(0).is_some());
        assert_eq!(faces.faces_mut().count(), 1);
        let _ = faces.read_face(&(), 0, 0, 100, &mut None, &mut None);
        assert_eq!(
            faces.generation(),
            start,
            "a reach and a read change no link"
        );
        let mut seen = start;
        let mut moved = |faces: &Supervised<Net>, what: &str| {
            assert_ne!(faces.generation(), seen, "{what} is a change");
            seen = faces.generation();
        };
        faces.put_link(0, Link::Idle);
        moved(&faces, "a link put in");
        faces.establish(0);
        moved(&faces, "a link brought up");
        let other = TestFace {
            life: idle_life(),
            id: 1,
            link: Link::Idle,
        };
        assert!(faces.place_face(1, other).is_ok());
        moved(&faces, "a face placed");
        assert_eq!(faces.drop_face(&(), 1), Some(1));
        moved(&faces, "a face dropped");
        faces.end_faces(&mut (), true, |_| {});
        moved(&faces, "the links ended");
    }

    /// A dial answers what its network answered once.
    #[test]
    fn a_dial_answers_once() {
        let mut dial = Dial::new(Answer(Some(Err(LinkOpenError::Refused)), None));
        assert!(matches!(dial.answer(), Some(Err(LinkOpenError::Refused))));
        assert!(dial.answer().is_none(), "answered once");
    }

    /// The endpoint a dial reaches is the session's own in the row its face's life dials, unless
    /// the dial names one apart (with `listen`), and what a dial holds of an endpoint is that
    /// name alone, with the node a dial for a node names. Turned red by a named endpoint read as
    /// the life's row, a row kept in what the dial holds, or the node dropped on the way.
    #[test]
    fn a_dials_endpoint_is_its_lifes_row_unless_it_names_one_apart() {
        assert_eq!(
            DialEndpoint::of(2, DialNamed::default()),
            DialEndpoint::Listed(2)
        );
        assert_eq!(DialEndpoint::Listed(2).into_named(), DialNamed::default());
        #[cfg(feature = "listen")]
        {
            let text = LocatorText::try_from("tcp/1.2.3.4:1").expect("a row");
            let named = DialNamed::apart(text.clone());
            assert_eq!(
                DialEndpoint::of(2, named.clone()),
                DialEndpoint::Named(text.clone(), None)
            );
            assert_eq!(DialEndpoint::Named(text.clone(), None).into_named(), named);
            assert_eq!(
                DialEndpoint::of(2, named).node(),
                None,
                "a text names no node"
            );
            let node = [0xA1; 16];
            let for_node = DialNamed::for_node(text.clone(), node);
            let endpoint = DialEndpoint::of(2, for_node.clone());
            assert_eq!(endpoint, DialEndpoint::Named(text, Some(node)));
            assert_eq!(endpoint.node(), Some(node), "the node goes with the text");
            assert_eq!(endpoint.into_named(), for_node);
            assert_eq!(DialEndpoint::Listed(2).node(), None);
            assert_eq!(DialEndpoint::Port(1).into_named(), DialNamed::default());
        }
    }

    /// Another face holds a node while its link to it is up, and a face never holds one for
    /// itself; once that face goes, no face holds the node.
    #[cfg(feature = "listen")]
    #[test]
    fn a_node_is_held_by_another_face_while_its_link_is_up() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let mut faces = supervisor(Link::Idle, 2);
        let other = TestFace {
            life: idle_life(),
            id: 1,
            link: Link::Placed(wire(&local, session(true, Some(&node)), false, false)),
        };
        assert!(faces.place_face(1, other).is_ok());
        assert!(faces.node_is_held(&(), &node, 100));
        assert!(
            !faces.node_is_held(&(), &node, 1),
            "a face does not hold the node for itself"
        );
        assert!(faces.drop_face(&(), 1).is_some());
        assert!(!faces.node_is_held(&(), &node, 100));
    }

    /// A face is read as the input its life takes: a dial's answer once, its dial then let go of
    /// and its endpoint handed over; a handshake's establishment before its end; an established
    /// link's end; and nothing for a face whose link moved, or one past the table. Turned red by a
    /// read that keeps an answered dial in the face, or reads an ended handshake that completed
    /// as ended.
    #[test]
    fn a_face_is_read_as_the_input_its_life_takes() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let mut faces = supervisor(Link::Idle, 2);
        faces.put_dial(0, dialing(Some(Err(LinkOpenError::Refused))));
        let (mut answer, mut dialled) = (None, None);
        let read = faces.read_face(&(), 0, 100, 0, &mut answer, &mut dialled);
        assert_eq!(read.input, LinkInput::DialRefused);
        assert!(matches!(answer, Some(Err(LinkOpenError::Refused))));
        assert_eq!(dialled, Some(DialEndpoint::Listed(0)));
        assert!(
            matches!(dial(&faces).link, Link::Idle),
            "the dial is let go of"
        );
        assert!(faces.face_dial(0).is_none(), "and its row with it");
        let again = faces.read_face(&(), 0, 100, 0, &mut None, &mut None);
        assert_eq!(again.input, LinkInput::Tick, "answered once");

        // The dial role's life is walked to its handshake, as the session's carrying out does.
        let face = faces.face_mut(0).expect("the dial role's face");
        let _ = face.life.input(LinkInput::Open, 0);
        let _ = face.life.input(LinkInput::DialMade, 0);
        let _ = face.life.input(LinkInput::HandshakeBegun, 0);
        faces.put_link(
            0,
            Link::Placed(wire(&local, session(true, None), false, true)),
        );
        let read = faces.read_face(&(), 0, 100, 0, &mut None, &mut None);
        assert_eq!(read.input, LinkInput::Established, "before its end");

        let face = faces.face_mut(0).expect("the dial role's face");
        let _ = face.life.input(LinkInput::Established, 0);
        assert_eq!(face.life.phase(), LinkPhase::Up);
        let read = faces.read_face(&(), 0, 100, 0, &mut None, &mut None);
        assert_eq!(
            read.input,
            LinkInput::Ended,
            "an established link that ended"
        );
        faces.put_link(
            0,
            Link::Placed(wire(&local, session(true, None), false, false)),
        );
        let read = faces.read_face(&(), 0, 100, 0, &mut None, &mut None);
        assert_eq!(read.input, LinkInput::Tick);

        let past = faces.read_face(&(), 9, 9, 0, &mut None, &mut None);
        assert_eq!(past.input, LinkInput::Tick, "past the table");
    }

    /// The dial role's face whose link was lost reads the departure of that link told once its
    /// place holds it no more, so its life dials again; a face that holds no link and waits for
    /// nothing reads only the time. Turned red by a look that reads nothing for a face with no
    /// link (`LinkRead::NOTHING`), which leaves the lost link's life departing for good.
    #[cfg(feature = "connectivity")]
    #[test]
    fn a_face_whose_link_was_lost_reads_its_departure_told() {
        let mut faces = supervisor(Link::Idle, 1);
        set_life(
            &mut faces,
            life_in(&[
                LinkInput::Open,
                LinkInput::DialMade,
                LinkInput::HandshakeBegun,
                LinkInput::Established,
                LinkInput::Ended,
            ]),
        );
        assert_eq!(
            faces.face(0).map(|face| face.life.phase()),
            Some(LinkPhase::Departing)
        );
        let read = faces.read_face(&(), 0, 100, 0, &mut None, &mut None);
        assert_eq!(read.input, LinkInput::DepartureTold);
        set_life(&mut faces, backing_off());
        let read = faces.read_face(&(), 0, 100, 0, &mut None, &mut None);
        assert_eq!(read.input, LinkInput::Tick, "a wait reads only the time");
    }
    /// A face is read in the role of its row: the first, which the table never lets go of, is the
    /// dial role's, and any other, or one past the table, one taken besides. Turned red by a role
    /// read off anything but the row.
    #[test]
    fn a_face_is_read_in_the_role_of_its_row() {
        let mut faces = supervisor(Link::Idle, 2);
        let taken = TestFace {
            life: idle_life(),
            id: 1,
            link: Link::Idle,
        };
        assert!(faces.place_face(1, taken).is_ok());
        assert_eq!(
            faces.read_face(&(), 0, 100, 0, &mut None, &mut None).role,
            LinkRole::Dial
        );
        #[cfg(feature = "listen")]
        {
            assert_eq!(
                faces.read_face(&(), 1, 1, 0, &mut None, &mut None).role,
                LinkRole::Taken
            );
            assert_eq!(
                faces.read_face(&(), 9, 9, 0, &mut None, &mut None).role,
                LinkRole::Taken
            );
        }
        // Without `listen` no face is taken besides the dial: a place past the first is read in the
        // one role there is.
        #[cfg(not(feature = "listen"))]
        {
            assert_eq!(
                faces.read_face(&(), 1, 1, 0, &mut None, &mut None).role,
                LinkRole::Dial
            );
            assert_eq!(
                faces.read_face(&(), 9, 9, 0, &mut None, &mut None).role,
                LinkRole::Dial
            );
        }
    }

    /// A table of the dial role's face alone reads every place in that role, so a step of such a
    /// session never names a face to remove; a dial role's face that stands by finds no node held,
    /// as no other face is there to hold one. Turned red by a role read off the place in such a
    /// table.
    #[test]
    fn a_table_of_one_face_reads_every_place_in_the_dial_role() {
        #[cfg(feature = "listen")]
        let link = Link::Idle;
        #[cfg(not(feature = "listen"))]
        let link = Link::Idle;
        let mut faces: Supervised<Net, TestFace, 1> = Supervised::new(
            Net,
            TestFace {
                id: 100,
                link,
                life: idle_life(),
            },
            1,
            2,
        )
        .expect("the heap holds two waits");
        assert!(!faces.takes_faces());
        assert!(
            supervisor(Link::Idle, 2).takes_faces(),
            "CONTROL: a table of many faces takes them"
        );
        assert_eq!(
            faces.read_face(&(), 0, 100, 0, &mut None, &mut None).role,
            LinkRole::Dial
        );
        assert_eq!(
            faces.read_face(&(), 1, 1, 0, &mut None, &mut None).role,
            LinkRole::Dial
        );
        #[cfg(feature = "listen")]
        assert_eq!(
            faces.read_face(&(), 0, 100, 0, &mut None, &mut None).input,
            LinkInput::Tick
        );
    }

    /// A dial that is over is let go of and hands over the endpoint it dialled, the session's own
    /// in the row its life dialled it to, or, with `listen`, the one it names apart, its own
    /// text whole; the face waits from then. A face that held no dial waits all the same and
    /// hands none, and a face past the table is left as it is.
    #[test]
    fn an_ended_dial_hands_over_its_endpoint_and_its_face_waits() {
        let mut faces = supervisor(Link::Idle, 2);
        faces.put_dial(0, dialing(None));
        assert_eq!(faces.end_dial(0, 3), Some(DialEndpoint::Listed(3)));
        assert!(matches!(dial(&faces).link, Link::Idle));
        assert!(faces.face_dial(0).is_none(), "the row is let go of");

        #[cfg(feature = "listen")]
        {
            let text = LocatorText::try_from("tcp/1.2.3.4:1").expect("a row");
            let named = Dial::named(
                DialNamed::apart(text.clone()),
                Begun::alone(Answer(None, None)),
            );
            faces.put_dial(0, named);
            assert_eq!(
                faces.end_dial(0, 3),
                Some(DialEndpoint::Named(text, None)),
                "a name apart, not the row"
            );
        }

        faces.put_link(0, Link::Idle);
        assert_eq!(faces.end_dial(0, 0), None, "no dial, no endpoint");
        assert!(matches!(dial(&faces).link, Link::Idle));

        assert_eq!(faces.end_dial(5, 0), None, "past the table");
        assert!(matches!(dial(&faces).link, Link::Idle));
    }

    /// A dial is asked once where it is put: one under way is put in the face, and one answered
    /// at once is handed back with its answer, the face keeping the dial it held. Turned red by an
    /// answered dial put in the face, or one under way handed back and not put there.
    #[test]
    fn a_dial_under_way_is_put_in_its_face_and_one_answered_is_handed_back() {
        let (asks, answered_asks) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let mut faces = supervisor(Link::Idle, 1);
        let answered = faces.ask_dial(0, Begun::alone(Answer(None, Some(asks.clone()))));
        assert!(answered.is_none(), "the dial is under way");
        assert_eq!(asks.get(), 1, "asked once");
        assert!(matches!(dial(&faces).link, Link::Dialing(_)));
        assert!(
            faces.face_dial(0).is_some(),
            "the face holds the dial under way"
        );
        assert_eq!(
            Rc::strong_count(&asks),
            2,
            "the face's dial holds its count"
        );

        let answered = faces.ask_dial(
            0,
            Begun::alone(Answer(
                Some(Err(LinkOpenError::Refused)),
                Some(answered_asks.clone()),
            )),
        );
        assert!(matches!(answered, Some(Err(LinkOpenError::Refused))));
        assert_eq!(answered_asks.get(), 1, "asked once");
        assert_eq!(
            Rc::strong_count(&answered_asks),
            1,
            "an answered dial is not put in the face"
        );
        assert_eq!(
            Rc::strong_count(&asks),
            2,
            "the face keeps the dial it held"
        );
    }

    /// A dial under way is asked where it lies in its face: unanswered, it stays there; answered,
    /// it is let go of, the face holds no link, and the answer is handed back with the endpoint it
    /// dialled. A face that holds no dial and one past the table answer nothing, and nothing is
    /// asked of them. Turned red by an answered dial left in its face, or by one taken out of it
    /// while the network has not answered (`LinkSupervisor::answer_face_dial`).
    #[test]
    fn a_dial_is_answered_where_it_lies_in_its_face() {
        let asks = Rc::new(Cell::new(0));
        let under_way = Answer(None, Some(asks.clone()));
        let mut faces = supervisor(Link::Idle, 1);
        faces.put_dial(0, Dial::new(under_way));
        assert!(
            faces.answer_face_dial(&(), 0).is_none(),
            "the network has not answered"
        );
        assert_eq!(asks.get(), 1, "asked once");
        assert!(
            faces.face_dial(0).is_some(),
            "a dial under way stays in its face"
        );

        // The face's life dials its second endpoint: the first refused at once.
        let life = &mut faces.face_mut(0).expect("the dial role's face").life;
        life.input(LinkInput::Open, 0);
        life.input(LinkInput::DialRefused, 0);
        let refused = Answer(Some(Err(LinkOpenError::Refused)), Some(asks.clone()));
        faces.put_dial(0, Dial::new(refused));
        let Some((answer, endpoint)) = faces.answer_face_dial(&(), 0) else {
            panic!("the network answered");
        };
        assert!(matches!(answer, Err(LinkOpenError::Refused)));
        assert_eq!(
            endpoint,
            DialEndpoint::Listed(1),
            "the endpoint its face's life dials"
        );
        assert_eq!(asks.get(), 2, "asked once more");
        assert!(
            matches!(dial(&faces).link, Link::Idle),
            "an answered dial is let go of"
        );
        assert!(faces.face_dial(0).is_none(), "with its row");

        assert!(
            faces.answer_face_dial(&(), 0).is_none(),
            "no dial, no answer"
        );
        assert!(faces.answer_face_dial(&(), 5).is_none(), "past the table");
        assert_eq!(asks.get(), 2, "nothing asked of a face that holds no dial");
    }

    /// A face's dial lies in its place's row of the dials, and the row is emptied when the face
    /// goes: the stack's dial is let go of with the face, and a link put in over a dial lets it go
    /// as well; a dial given to a face past the table is let go of at once. CONTROL: the dial
    /// role's row holds no dial of the other face. Turned red by a dropped face whose dial stays in
    /// its place's row (`TablePlace::clear`), or a link put over a dial that leaves the dial there
    /// (`LinkSupervisor::put_link`).
    #[test]
    fn a_faces_dial_row_is_emptied_when_the_face_goes() {
        let held = Rc::new(Cell::new(0));
        let under_way = || Answer(None, Some(held.clone()));
        let mut faces = supervisor(Link::Idle, 2);
        let other = TestFace {
            life: idle_life(),
            id: 1,
            link: Link::Idle,
        };
        assert!(faces.place_face(1, other).is_ok());
        faces.put_dial(1, Dial::new(under_way()));
        assert!(
            faces.face_dial(1).is_some(),
            "the dial lies in the face's row"
        );
        assert!(faces.face_dial(0).is_none(), "CONTROL: the dial role's row");
        assert_eq!(Rc::strong_count(&held), 2, "the row holds the stack's dial");

        assert_eq!(faces.drop_face(&(), 1), Some(1));
        assert_eq!(
            Rc::strong_count(&held),
            1,
            "the stack's dial is let go of with its face"
        );
        let next = TestFace {
            life: idle_life(),
            id: 2,
            link: Link::Idle,
        };
        assert!(faces.place_face(1, next).is_ok());
        assert!(faces.face_dial(1).is_none(), "the next face holds no dial");

        faces.put_dial(0, Dial::new(under_way()));
        assert_eq!(Rc::strong_count(&held), 2);
        faces.put_link(0, Link::Idle);
        assert_eq!(Rc::strong_count(&held), 1, "a link put in lets the dial go");
        assert!(faces.face_dial(0).is_none());

        faces.put_dial(5, Dial::new(under_way()));
        assert_eq!(Rc::strong_count(&held), 1, "no row past the table");
        assert_eq!(held.get(), 0, "no dial was asked");
    }

    /// The node a face's handshake reached is the one it stands by for only while another face
    /// reaches it; a face with no link, or one past the table, reached none.
    #[test]
    fn a_face_stands_by_for_its_node_only_while_another_face_reaches_it() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let mut faces = supervisor(
            Link::Placed(wire(&local, session(false, Some(&node)), false, false)),
            2,
        );
        assert!(
            faces.held_node(&(), 0, 100).is_none(),
            "no other face reaches it"
        );
        let other = TestFace {
            life: idle_life(),
            id: 1,
            link: Link::Placed(wire(&local, session(true, Some(&node)), false, false)),
        };
        assert!(faces.place_face(1, other).is_ok());
        assert!(faces.held_node(&(), 0, 100) == Some(held_node()));
        assert!(faces.drop_face(&(), 1).is_some());
        assert!(faces.held_node(&(), 0, 100).is_none());
        faces.put_link(0, Link::Idle);
        assert!(
            faces.held_node(&(), 0, 100).is_none(),
            "a face with no link"
        );
        assert!(
            faces.held_node(&(), 9, 100).is_none(),
            "a face past the table"
        );
    }

    /// `session`, as the half of a link this node dialled.
    #[cfg(feature = "listen")]
    fn dialled(session: Session) -> Session {
        Session {
            dialled: true,
            ..session
        }
    }

    /// A node whose zid orders above `[7, 1]`, the node these tests reach, in either
    /// `link-tie-order`: its first byte is higher and so is its number.
    #[cfg(feature = "listen")]
    fn above_the_node() -> SessionZid {
        SessionZid::new(&[9, 9]).expect("a zid")
    }

    /// A node whose zid orders below `[7, 1]` in either `link-tie-order`.
    #[cfg(feature = "listen")]
    fn below_the_node() -> SessionZid {
        SessionZid::new(&[3]).expect("a zid")
    }

    /// A session not yet told its own node judges a second link alike in either
    /// `link-tie-order`, which is why it names no order of the build's: its node, none, orders
    /// below every zid, so the link it dialled is the one kept. Turned red by a judgement whose
    /// untold node reads differently by the order, or orders above a node.
    #[cfg(feature = "listen")]
    #[test]
    fn an_untold_node_judges_a_second_link_alike_in_either_order() {
        let at = SessionZid::new(&[7, 1]).expect("a zid");
        for node in [above_the_node(), below_the_node(), at] {
            let node = node.as_slice();
            for (held, new) in [(false, true), (true, false), (true, true), (false, false)] {
                let by = |order| judge_second_link_by(order, held, new, &[], node);
                assert_eq!(by(LinkTieOrder::ZidNumber), by(LinkTieOrder::ZidBytes));
            }
            assert_eq!(
                judge_second_link_by(LinkTieOrder::ZidBytes, false, true, &[], node),
                SecondLink::Replace,
                "the link the untold node dialled is kept"
            );
        }
    }

    /// Under the `link-admission` policy off, two nodes that dial each other at once keep, at each
    /// end, the link the lower zid dialled, judged once both links are up: the link that comes up
    /// first is kept whatever the zids say and ends nothing, and the second is judged as it comes
    /// up, so the end state is the same in either order. Where the session's zid is the lower one
    /// the dial role's link is kept: up second, it ends the taken face's link; up first, the taken
    /// face goes as it comes up. Where the node's zid is the lower one the taken face's link is
    /// kept and the dial role's goes the same two ways. Turned red by a rule that ends a link up
    /// for a crossing one still in its handshake (`LinkSupervisor::read_node`), which ends the
    /// link a node that keeps its first one holds up, and leaves the pair none.
    #[cfg(feature = "listen")]
    #[test]
    fn crossing_links_are_judged_once_both_are_up_without_the_admission() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let order = SessionPolicy::defaults().link_tie_order();
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        // The dial role's link and a taken face's, both to `node`, both in their handshakes,
        // judged as a session under the policy off judges them, and the counts of the Close each
        // link's peer was told.
        let pair = |local_zid: SessionZid| {
            let (dial, taken) = (
                dialled(session(false, Some(&node))),
                session(false, Some(&node)),
            );
            let ended = (dial.ended.clone(), taken.ended.clone());
            let mut faces = supervisor(Link::Placed(wire(&local, dial, false, true)), 2);
            faces.links.tie_links_by(local_zid, order);
            faces.links.admit_links(false);
            let taken = TestFace {
                life: idle_life(),
                id: 1,
                link: Link::Placed(wire(&local, taken, false, true)),
            };
            assert!(faces.place_face(1, taken).is_ok());
            (faces, ended)
        };
        // The face at `at` reads its link established, and its life is brought up with it.
        let comes_up = |faces: &mut Supervised<Net>, at: usize| {
            let id = if at == 0 { 100 } else { 1 };
            let read =
                faces.read_dial_node(&(), at, id, handshaking, LinkInput::Established, false);
            if read == LinkInput::Established {
                faces.face_mut(at).expect("the face").life = up_life();
            }
            read
        };

        for (local_zid, dial_kept) in [(below_the_node(), true), (above_the_node(), false)] {
            // The dial role's link up first.
            let (mut faces, (dial_ended, taken_ended)) = pair(local_zid);
            assert_eq!(
                (comes_up(&mut faces, 0), dial_ended.get(), taken_ended.get()),
                (LinkInput::Established, 0, 0),
                "dial kept {dial_kept}, dial role first: kept, nothing ended yet"
            );
            assert_eq!(
                (comes_up(&mut faces, 1), dial_ended.get(), taken_ended.get()),
                if dial_kept {
                    (LinkInput::HeldElsewhere, 0, 0)
                } else {
                    (LinkInput::Established, 1, 0)
                },
                "dial kept {dial_kept}, then the taken face: judged by the zids"
            );

            // The taken face's link up first, the dial role's still in its handshake.
            let (mut faces, (dial_ended, taken_ended)) = pair(local_zid);
            assert_eq!(
                (comes_up(&mut faces, 1), dial_ended.get(), taken_ended.get()),
                (LinkInput::Established, 0, 0),
                "dial kept {dial_kept}, taken face first: kept, nothing ended yet"
            );
            assert_eq!(
                (comes_up(&mut faces, 0), dial_ended.get(), taken_ended.get()),
                if dial_kept {
                    (LinkInput::Established, 0, 1)
                } else {
                    (LinkInput::HeldElsewhere, 0, 0)
                },
                "dial kept {dial_kept}, then the dial role: judged by the zids"
            );
        }
    }

    /// Under the `link-admission` policy off, a node that keeps its first link and has dialled
    /// this session first: the link it dialled comes up while the dial role's, to the same node,
    /// is still in its handshake, though the session's zid is the lower. That link is kept and
    /// ends nothing, the node then cuts the dial role's handshake, and the dial role stands by
    /// for the node while the link it dialled holds it, dialling nothing. Turned red by a rule
    /// that ends the link up for the dial role's in its handshake by the zids
    /// (`LinkSupervisor::read_node`): the session closes the link its peer holds, the peer cuts
    /// the dial role's, and the dial role dials the node again with none left between them.
    #[cfg(feature = "listen")]
    #[test]
    fn a_link_up_from_a_node_that_keeps_its_first_is_kept_and_the_dial_role_stands_by() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        let (dial, taken) = (
            dialled(session(false, Some(&node))),
            session(true, Some(&node)),
        );
        let (dial_ended, taken_ended) = (dial.ended.clone(), taken.ended.clone());
        let mut faces = supervisor(Link::Placed(wire(&local, dial, false, true)), 2);
        faces
            .links
            .tie_links_by(below_the_node(), SessionPolicy::defaults().link_tie_order());
        faces.links.admit_links(false);
        set_life(
            &mut faces,
            life_in(&[
                LinkInput::Open,
                LinkInput::DialMade,
                LinkInput::HandshakeBegun,
            ]),
        );
        let taken = TestFace {
            life: idle_life(),
            id: 1,
            link: Link::Placed(wire(&local, taken, false, true)),
        };
        assert!(faces.place_face(1, taken).is_ok());

        assert_eq!(
            faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false),
            LinkInput::Established,
            "the link the node dialled is kept"
        );
        assert_eq!(
            (dial_ended.get(), taken_ended.get()),
            (0, 0),
            "neither link's peer is told an end"
        );
        faces.face_mut(1).expect("the taken face").life = up_life();
        let cut = faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Ended, true);
        assert_eq!(cut, LinkInput::HeldElsewhere, "the cut handshake stands by");
        let face = faces.face_mut(0).expect("the dial role's face");
        assert!(face.life.input(cut, 0).end_handshake().is_some());
        assert_eq!(face.life.phase(), LinkPhase::Held);
        faces.put_link(0, Link::Idle);
        assert_eq!(
            faces.read_dial_node(&(), 0, 100, LinkPhase::Held, LinkInput::Tick, false),
            LinkInput::Tick,
            "the dial role dials nothing while the link up holds the node"
        );
        assert_eq!(taken_ended.get(), 0, "the link up is never told an end");
    }

    /// A link up, as its life brought it up.
    #[cfg(feature = "listen")]
    fn up_life() -> UnicastLink {
        life_in(&[
            LinkInput::Open,
            LinkInput::DialMade,
            LinkInput::HandshakeBegun,
            LinkInput::Established,
        ])
    }

    /// With the link admission, a link that comes up at a node the session holds a link up to is
    /// refused, whichever way each went and whichever zid is lower, and the link up is kept, its
    /// peer told no end: the admission's books settled the two while both were in their
    /// handshakes. A dial role refused so stands by while the link up holds the node, and dials
    /// nothing. The CONTROL is the session told it admits nothing (its `link-admission` policy
    /// off), where two crossing links both up are judged by the zids: the session's zid the
    /// lower, the dial role's link is kept and the taken one's peer told its end. Turned red by a
    /// rule that ends a link up for a crossing one under the admission, which leaves a node that
    /// keeps its first link (one that cuts a second link to a node it holds) with no link, each
    /// end dialling again.
    #[cfg(feature = "link-admission")]
    #[test]
    fn a_crossing_link_beside_one_up_is_refused_and_the_one_up_kept() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let order = SessionPolicy::defaults().link_tie_order();
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        // The dial role's link to `node` and a taken face's, the dial role's life up when
        // `dial_up` and the taken face's when `taken_up`, each wire established with its life,
        // and the counts of the Close each link's peer was told.
        let pair = |local_zid: SessionZid, dial_up: bool, taken_up: bool| {
            let (dial, taken) = (
                dialled(session(dial_up, Some(&node))),
                session(taken_up, Some(&node)),
            );
            let ended = (dial.ended.clone(), taken.ended.clone());
            let life = |up: bool| if up { up_life() } else { idle_life() };
            let mut faces: Supervised<Net> = Supervised::new(
                Net,
                TestFace {
                    id: 100,
                    link: Link::Placed(wire(&local, dial, false, true)),
                    life: life(dial_up),
                },
                2,
                2,
            )
            .expect("the heap holds two waits");
            faces.links.tie_links_by(local_zid, order);
            let taken = TestFace {
                life: life(taken_up),
                id: 1,
                link: Link::Placed(wire(&local, taken, false, true)),
            };
            assert!(faces.place_face(1, taken).is_ok());
            (faces, ended)
        };

        for (local_zid, lower) in [
            (below_the_node(), "this session's"),
            (above_the_node(), "the node's"),
        ] {
            // The node dialled first and its link is up: the dial role's comes up beside it.
            let (mut faces, (dial_ended, taken_ended)) = pair(local_zid, false, true);
            assert_eq!(
                faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Established, false),
                LinkInput::HeldElsewhere,
                "the lower zid {lower}: the dial role's link is refused"
            );
            assert_eq!(
                (dial_ended.get(), taken_ended.get()),
                (0, 0),
                "the lower zid {lower}: the link up is kept, no peer told an end"
            );
            assert_ne!(
                faces.read_dial_node(&(), 0, 100, LinkPhase::Held, LinkInput::Tick, false),
                LinkInput::NodeFree,
                "the lower zid {lower}: the dial role stands by while the link up holds the node"
            );

            // The session dialled first and its link is up: the taken face's comes up beside it.
            let (mut faces, (dial_ended, taken_ended)) = pair(local_zid, true, false);
            assert_eq!(
                faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false),
                LinkInput::HeldElsewhere,
                "the lower zid {lower}: the taken face's link is refused"
            );
            assert_eq!(
                (dial_ended.get(), taken_ended.get()),
                (0, 0),
                "the lower zid {lower}: the dial role's link up is kept, no peer told an end"
            );
        }

        let (mut faces, (dial_ended, taken_ended)) = pair(below_the_node(), false, true);
        faces.links.admit_links(false);
        assert_eq!(
            faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Established, false),
            LinkInput::Established,
            "CONTROL: under the policy off, both up, the link the lower zid dialled is kept"
        );
        assert_eq!(
            (dial_ended.get(), taken_ended.get()),
            (0, 1),
            "CONTROL: the taken face's peer is told its link ends"
        );
    }

    /// With the link admission, a crossing link still in its handshake is the admission's to
    /// settle, which both ends' books do alike: a link that comes up beside it is kept, whichever
    /// zid is lower, and neither link's peer is told an end. The CONTROL is the same pair with the
    /// crossing link up, which the rule judges by the zids: the taken face's link, the one the
    /// lower zid dialled, is kept and the dial role's peer told its end. Turned red by a rule that
    /// ends a link that came up for a crossing one still in its handshake
    /// (`LinkSupervisor::rival_link`), which leaves two nodes that dialled each other at once with
    /// no link where each book kept the same one.
    #[cfg(feature = "link-admission")]
    #[test]
    fn with_the_admission_a_crossing_link_in_its_handshake_ends_no_link_that_came_up() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let order = SessionPolicy::defaults().link_tie_order();
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        // The dial role's link to `node`, up when `dial_up` and in its handshake otherwise, and a
        // taken face's link to it, and the counts of the Close each link's peer was told.
        let pair = |local_zid: SessionZid, dial_up: bool| {
            let (dial, taken) = (
                dialled(session(dial_up, Some(&node))),
                session(false, Some(&node)),
            );
            let ended = (dial.ended.clone(), taken.ended.clone());
            let mut faces = supervisor(Link::Placed(wire(&local, dial, false, true)), 2);
            faces.links.tie_links_by(local_zid, order);
            let taken = TestFace {
                life: idle_life(),
                id: 1,
                link: Link::Placed(wire(&local, taken, false, true)),
            };
            assert!(faces.place_face(1, taken).is_ok());
            (faces, ended)
        };
        let taken_up = |faces: &mut Supervised<Net>| {
            faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false)
        };

        for (local_zid, lower) in [
            (below_the_node(), "this session's"),
            (above_the_node(), "the node's"),
        ] {
            let (mut faces, (dial_ended, taken_ended)) = pair(local_zid, false);
            assert_eq!(
                taken_up(&mut faces),
                LinkInput::Established,
                "the lower zid {lower}: the taken face's link is kept"
            );
            assert_eq!(
                (dial_ended.get(), taken_ended.get()),
                (0, 0),
                "the lower zid {lower}: no peer is told its link ends"
            );
        }
        let (mut faces, (dial_ended, taken_ended)) = pair(above_the_node(), true);
        assert_eq!(
            taken_up(&mut faces),
            LinkInput::Established,
            "CONTROL: the link the lower zid dialled is kept"
        );
        assert_eq!(
            (dial_ended.get(), taken_ended.get()),
            (1, 0),
            "CONTROL: the dial role's peer is told its link ends"
        );
    }

    /// With the link admission, a second link to a node the same way as one up is no rival of it
    /// where both ran the multilink extension: it comes up, for the session's join to take or
    /// close, and the first is told no end. Where only one of the two ran it, the second is
    /// refused as before. Turned red by a rule that judges two links of one session against each
    /// other, which leaves a session that holds more links to a node one, or that lets a link
    /// through beside one that did not run the extension.
    #[cfg(all(feature = "link-admission", feature = "transport-multilink"))]
    #[test]
    fn with_the_admission_links_that_both_ran_the_multilink_extension_are_no_rivals() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        let joining = |session: Session, joins: bool| Session { joins, ..session };
        for (first_joins, second_joins, kept) in [
            (true, true, LinkInput::Established),
            (true, false, LinkInput::HeldElsewhere),
            (false, true, LinkInput::HeldElsewhere),
        ] {
            let first = joining(dialled(session(true, Some(&node))), first_joins);
            let first_ended = first.ended.clone();
            let mut faces = supervisor(Link::Placed(wire(&local, first, false, true)), 2);
            faces
                .links
                .tie_links_by(below_the_node(), SessionPolicy::defaults().link_tie_order());
            faces.links.admit_links(true);
            let second = joining(dialled(session(true, Some(&node))), second_joins);
            let face = TestFace {
                life: idle_life(),
                id: 1,
                link: Link::Placed(wire(&local, second, false, true)),
            };
            assert!(faces.place_face(1, face).is_ok());
            assert_eq!(
                (
                    faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false),
                    first_ended.get()
                ),
                (kept, 0),
                "the first ran the extension {first_joins}, the second {second_joins}"
            );
        }
    }

    /// A second link this session dialled to a node it holds a link up to, the same way as that
    /// one: a face of its own in a build without the link admission, or in one told the session
    /// admits nothing (its `link-admission` policy off), as zenoh-pico's peer keeps each link it
    /// dials; with the admission, as told nothing, the second is refused, the link up first kept.
    /// The CONTROL is a crossing link, which the rule ends in both builds and under both values.
    /// Turned red by a rule that judges a second link that went the same way without the
    /// admission or under the policy off, or not with the admission told nothing.
    #[cfg(feature = "listen")]
    #[test]
    fn a_second_link_the_same_way_is_judged_only_with_the_admission() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        // A link this session dialled to `node`, up, at the dial role's place, and a second one at
        // a taken place, dialled the way `second` says, in its handshake.
        let pair = |second: Session, admits: Option<bool>| {
            let first = dialled(session(true, Some(&node)));
            let ended = first.ended.clone();
            let mut faces = supervisor(Link::Placed(wire(&local, first, false, true)), 2);
            faces
                .links
                .tie_links_by(below_the_node(), SessionPolicy::defaults().link_tie_order());
            if let Some(admits) = admits {
                faces.links.admit_links(admits);
            }
            let face = TestFace {
                life: idle_life(),
                id: 1,
                link: Link::Placed(wire(&local, second, false, true)),
            };
            assert!(faces.place_face(1, face).is_ok());
            (faces, ended)
        };
        let up = |faces: &mut Supervised<Net>| {
            faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false)
        };

        let (mut faces, first_ended) = pair(dialled(session(false, Some(&node))), None);
        #[cfg(not(feature = "link-admission"))]
        assert_eq!(
            (up(&mut faces), first_ended.get()),
            (LinkInput::Established, 0),
            "without the admission the second link is a face of its own"
        );
        #[cfg(feature = "link-admission")]
        assert_eq!(
            (up(&mut faces), first_ended.get()),
            (LinkInput::HeldElsewhere, 0),
            "with the admission the link up first is kept"
        );
        let (mut faces, first_ended) = pair(dialled(session(false, Some(&node))), Some(true));
        assert_eq!(
            (up(&mut faces), first_ended.get()),
            if cfg!(feature = "link-admission") {
                (LinkInput::HeldElsewhere, 0)
            } else {
                (LinkInput::Established, 0)
            },
            "told the session admits its links, the build's admission decides"
        );
        let (mut faces, first_ended) = pair(dialled(session(false, Some(&node))), Some(false));
        assert_eq!(
            (up(&mut faces), first_ended.get()),
            (LinkInput::Established, 0),
            "under the policy off the second link is a face of its own"
        );

        // CONTROL: the second link went the other way, so the two crossed, and comes up beside
        // the first, up; the session's zid is the lower, so the link it dialled, the first, is
        // kept and the second refused.
        for admits in [None, Some(true), Some(false)] {
            let (mut faces, first_ended) = pair(session(false, Some(&node)), admits);
            set_life(&mut faces, up_life());
            assert_eq!(
                (up(&mut faces), first_ended.get()),
                (LinkInput::HeldElsewhere, 0),
                "a crossing link is judged in every build, admitting {admits:?}"
            );
        }
    }

    /// The dial role's handshake that ends at a node another face holds is read as held
    /// elsewhere, and its life stands by; while the other face holds the node nothing moves it,
    /// and once that face goes the node is read as free. CONTROL: with no other face, the same
    /// end is read as ended. Turned red by a stand-by left to a link the life no longer holds.
    #[cfg(feature = "listen")]
    #[test]
    fn the_dial_role_stands_by_while_another_face_holds_its_node() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let mut faces = supervisor(
            Link::Placed(wire(&local, session(false, Some(&node)), false, true)),
            2,
        );
        set_life(
            &mut faces,
            life_in(&[
                LinkInput::Open,
                LinkInput::DialMade,
                LinkInput::HandshakeBegun,
            ]),
        );
        assert_eq!(
            faces.read_face(&(), 0, 100, 0, &mut None, &mut None).input,
            LinkInput::Ended,
            "CONTROL: no other face holds the node"
        );
        let other = TestFace {
            life: idle_life(),
            id: 1,
            link: Link::Placed(wire(&local, session(true, Some(&node)), false, false)),
        };
        assert!(faces.place_face(1, other).is_ok());
        let read = faces.read_face(&(), 0, 100, 0, &mut None, &mut None);
        assert_eq!(read.input, LinkInput::HeldElsewhere);
        let face = faces.face_mut(0).expect("the dial role's face");
        assert!(face.life.input(read.input, 0).end_handshake().is_some());
        assert_eq!(face.life.phase(), LinkPhase::Held);
        faces.put_link(0, Link::Idle);
        assert_eq!(
            faces.read_face(&(), 0, 100, 0, &mut None, &mut None).input,
            LinkInput::Tick,
            "the other face holds the node still"
        );
        assert!(faces.drop_face(&(), 1).is_some());
        assert_eq!(
            faces.read_face(&(), 0, 100, 0, &mut None, &mut None).input,
            LinkInput::NodeFree
        );
    }

    /// An owner that reads each face's link itself has the node of the dial role's face read as
    /// `read_face` reads it: a handshake over at a node another face holds is held elsewhere, the
    /// face that stands by is told the node is free once no face holds it, and a taken face's
    /// handshake over at a held node is held elsewhere with no stand-by of the dial role's.
    /// CONTROL: with no other face the end is read as it came. Turned red by a reading that takes
    /// the face at the first place for a taken one, or reads a taken face's node as the dial
    /// role's.
    #[cfg(feature = "listen")]
    #[test]
    fn an_owner_that_reads_its_links_itself_reads_the_dial_roles_node_as_read_face_does() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let mut faces = supervisor(
            Link::Placed(wire(&local, session(false, Some(&node)), false, true)),
            2,
        );
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        assert_eq!(
            faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Ended, true),
            LinkInput::Ended,
            "CONTROL: no other face holds the node"
        );
        let other = TestFace {
            life: idle_life(),
            id: 1,
            link: Link::Placed(wire(&local, session(true, Some(&node)), false, false)),
        };
        assert!(faces.place_face(1, other).is_ok());
        assert_eq!(
            faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Ended, true),
            LinkInput::HeldElsewhere,
            "a taken face's handshake over at a held node goes with it"
        );
        assert_eq!(
            faces.read_dial_node(&(), 0, 100, LinkPhase::Held, LinkInput::Tick, false),
            LinkInput::NodeFree,
            "the dial role stands by for no node a taken face read"
        );
        assert_eq!(
            faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Ended, true),
            LinkInput::HeldElsewhere
        );
        faces.put_link(0, Link::Idle);
        assert_eq!(
            faces.read_dial_node(&(), 0, 100, LinkPhase::Held, LinkInput::Tick, false),
            LinkInput::Tick,
            "the other face holds the node still"
        );
        assert!(faces.drop_face(&(), 1).is_some());
        assert_eq!(
            faces.read_dial_node(&(), 0, 100, LinkPhase::Held, LinkInput::Tick, false),
            LinkInput::NodeFree
        );
    }

    /// A face added beside the dial role's to an endpoint of a node another face already holds,
    /// its handshake cut by the node rather than answered (a node that keeps its first link cuts
    /// a second one so), is read as held elsewhere and goes with its link: it dials the node no
    /// further, however long its retry lasts, as one the rule refused as it came up goes. A
    /// handshake given up at its deadline reads the same, an owner that reads its links itself
    /// reads it so too, and the session's `link-admission` policy changes none of it. CONTROL: the
    /// same cut at a node no face holds is an end, after which the face's retry dials its endpoint
    /// again. Turned red by a reading that judges only the dial role's handshake over at a held
    /// node (`LinkSupervisor::read_node`), which reads the cut as an end and leaves the added
    /// face dialling a node that cuts it for as long as its retry lasts.
    #[cfg(feature = "listen")]
    #[test]
    fn an_added_face_cut_in_its_handshake_at_a_held_node_goes_and_dials_no_further() {
        use wz_session_core::link_life::OpenRetry;

        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let (settled, node, free) = ([5u8, 5], [7u8, 1], [8u8, 2]);
        // A face added to the session's second endpoint, its retry without end, in its handshake
        // over a link that reached `reached` and was cut there.
        let added = |reached: &[u8]| TestFace {
            id: 2,
            link: Link::Placed(wire(
                &local,
                dialled(session(false, Some(reached))),
                false,
                true,
            )),
            life: life_as(
                LinkRole::Added { row: 1 },
                OpenRetry::Endless,
                &[
                    LinkInput::Open,
                    LinkInput::DialMade,
                    LinkInput::HandshakeBegun,
                ],
            ),
        };
        let handshaking = LinkPhase::Handshaking {
            row: 1,
            deadline_us: 0,
        };

        for admits in [None, Some(true), Some(false)] {
            // The dial role's link is up to the node it settled on, and `node` dialled this
            // session: the face taken for it holds a link up.
            let mut faces = supervisor(
                Link::Placed(wire(
                    &local,
                    dialled(session(true, Some(&settled))),
                    false,
                    false,
                )),
                3,
            );
            set_life(&mut faces, up_life());
            if let Some(admits) = admits {
                faces.links.admit_links(admits);
            }
            let taken = TestFace {
                id: 1,
                link: Link::Placed(wire(&local, session(true, Some(&node)), false, false)),
                life: life_as(
                    LinkRole::Taken,
                    OpenRetry::Once,
                    &[LinkInput::Taken, LinkInput::Established],
                ),
            };
            assert!(faces.place_face(1, taken).is_ok());

            assert!(faces.place_face(2, added(&free)).is_ok());
            let read = faces.read_face(&(), 2, 2, 0, &mut None, &mut None);
            assert_eq!(
                read.input,
                LinkInput::Ended,
                "CONTROL, admitting {admits:?}: no face holds the node"
            );
            let again = faces
                .face_mut(2)
                .expect("the added face")
                .life
                .input(read.input, 0);
            assert!(
                again.backs_off() && !again.removes(),
                "CONTROL, admitting {admits:?}: its retry dials the endpoint again"
            );
            assert!(faces.drop_face(&(), 2).is_some());

            assert!(faces.place_face(2, added(&node)).is_ok());
            let read = faces.read_face(&(), 2, 2, 0, &mut None, &mut None);
            assert_eq!(
                read.input,
                LinkInput::HeldElsewhere,
                "admitting {admits:?}: a cut at a node another face holds"
            );
            let gone = faces
                .face_mut(2)
                .expect("the added face")
                .life
                .input(read.input, 0);
            assert!(
                gone.removes(),
                "admitting {admits:?}: the face goes with its link"
            );
            assert!(
                !gone.backs_off() && gone.dial().is_none(),
                "admitting {admits:?}: and dials the node no further"
            );
            for input in [LinkInput::Ended, LinkInput::Tick] {
                assert_eq!(
                    faces.read_dial_node(&(), 2, 2, handshaking, input, true),
                    LinkInput::HeldElsewhere,
                    "admitting {admits:?}: an owner's own read of {input:?}"
                );
            }
            assert_eq!(
                faces.read_dial_node(&(), 0, 100, LinkPhase::Held, LinkInput::Tick, false),
                LinkInput::NodeFree,
                "admitting {admits:?}: the dial role stands by for no node an added face read"
            );
        }
    }

    /// The dial role's life in its handshake at the session's last endpoint, the first refused,
    /// its open retried as `open_retry` says.
    #[cfg(feature = "listen")]
    fn handshaking_at_the_last(open_retry: wz_session_core::link_life::OpenRetry) -> UnicastLink {
        life_as(
            LinkRole::Dial,
            open_retry,
            &[
                LinkInput::Open,
                LinkInput::DialRefused,
                LinkInput::DialMade,
                LinkInput::HandshakeBegun,
            ],
        )
    }

    /// A face taken for a link `node` dialled, still in its handshake.
    #[cfg(feature = "listen")]
    fn taken_in_its_handshake(local: &CoopLocalSet<Still>, node: &[u8]) -> TestFace {
        TestFace {
            id: 1,
            link: Link::Placed(wire(local, session(false, Some(node)), false, false)),
            life: life_as(
                LinkRole::Taken,
                wz_session_core::link_life::OpenRetry::Once,
                &[LinkInput::Taken],
            ),
        }
    }

    /// The dial role's handshake that is cut at a node whose own link to this session is still
    /// in its handshake stands by for it, as it does for a link up: of two nodes that dialled
    /// each other at once, the link one of them loses is closed while the one kept is still in
    /// its handshake (`link_admission::LinkBook`), and read as an end the cut would end a session
    /// whose open is tried once while that link comes up. The stand-by holds once that link is
    /// up, the open that waits for the dial role waits no more, and the session's
    /// `link-admission` policy changes none of it. CONTROL: the same life told its handshake
    /// ended ends the session. Turned red by a reading that stands the dial role by only for a
    /// link that is up (`LinkSupervisor::read_node`).
    #[cfg(feature = "listen")]
    #[test]
    fn the_dial_role_cut_beside_a_link_in_its_handshake_stands_by_for_it() {
        use wz_session_core::link_life::OpenRetry;

        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        assert!(
            handshaking_at_the_last(OpenRetry::Once)
                .input(LinkInput::Ended, 0)
                .ends_session(),
            "CONTROL: read as an end, the cut ends a session whose open is tried once"
        );

        for admits in [None, Some(true), Some(false)] {
            let mut faces = supervisor(
                Link::Placed(wire(
                    &local,
                    dialled(session(false, Some(&node))),
                    false,
                    true,
                )),
                2,
            );
            set_life(&mut faces, handshaking_at_the_last(OpenRetry::Once));
            if let Some(admits) = admits {
                faces.links.admit_links(admits);
            }
            assert!(faces
                .place_face(1, taken_in_its_handshake(&local, &node))
                .is_ok());

            let read = faces.read_face(&(), 0, 100, 0, &mut None, &mut None);
            assert_eq!(
                read.input,
                LinkInput::HeldElsewhere,
                "admitting {admits:?}: cut beside a link in its handshake"
            );
            let face = faces.face_mut(0).expect("the dial role's face");
            let held = face.life.input(read.input, 0);
            assert_eq!(
                held.end_handshake(),
                Some(1),
                "admitting {admits:?}: the handshake cut is ended"
            );
            assert!(
                !held.ends_session() && held.dial().is_none(),
                "admitting {admits:?}: no session ends and nothing is dialled"
            );
            assert_eq!(face.life.phase(), LinkPhase::Held);
            assert!(
                face.life.open_settled(),
                "admitting {admits:?}: an open waits for the dial role no more"
            );
            faces.put_link(0, Link::Idle);

            assert_eq!(
                faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false),
                LinkInput::Established,
                "admitting {admits:?}: the node's own link comes up"
            );
            let _ = faces
                .face_mut(1)
                .expect("the taken face")
                .life
                .input(LinkInput::Established, 0);
            assert_eq!(
                faces.read_face(&(), 0, 100, 0, &mut None, &mut None).input,
                LinkInput::Tick,
                "admitting {admits:?}: the dial role stands by while that link is up"
            );
        }
    }

    /// The dial role standing by with `life`, its handshake cut at `node` beside the face taken
    /// for a link that node dialled, which is still in its own handshake.
    #[cfg(feature = "listen")]
    fn standing_by_beside_a_handshake(
        local: &CoopLocalSet<Still>,
        node: &[u8],
        life: UnicastLink,
        admits: Option<bool>,
    ) -> Supervised<Net> {
        let mut faces = supervisor(
            Link::Placed(wire(
                local,
                dialled(session(false, Some(node))),
                false,
                true,
            )),
            2,
        );
        set_life(&mut faces, life);
        if let Some(admits) = admits {
            faces.links.admit_links(admits);
        }
        assert!(faces
            .place_face(1, taken_in_its_handshake(local, node))
            .is_ok());
        let read = faces.read_face(&(), 0, 100, 0, &mut None, &mut None);
        assert_eq!(
            read.input,
            LinkInput::HeldElsewhere,
            "admitting {admits:?}: cut beside a link in its handshake"
        );
        let face = faces.face_mut(0).expect("the dial role's face");
        let _ = face.life.input(read.input, 0);
        assert_eq!(face.life.phase(), LinkPhase::Held);
        faces.put_link(0, Link::Idle);
        faces
    }

    /// A stand-by the dial role began where its handshake was cut, beside a link still in its own
    /// handshake, is over once that link goes without coming up, and neither reached the node:
    /// the walk goes on from the endpoint the cut was at, as it does past a handshake that ended.
    /// The next endpoint is dialled; past the last, an open tried once ends the session, and one
    /// whose retry lasts waits its pace's first wait before any endpoint is dialled again. The
    /// session's `link-admission` policy changes none of it. CONTROL: once the link stood by for
    /// came up, its loss leaves the node free, and the first endpoint is dialled at once. Turned
    /// red by a stand-by that reads every node no face holds as free
    /// (`LinkSupervisor::read_node`), which dials the first endpoint at once, as often as the
    /// node cuts it, and counts no try of the open.
    #[cfg(feature = "listen")]
    #[test]
    fn a_stand_by_for_a_link_that_never_came_up_goes_on_by_the_walk_and_its_retry() {
        use wz_session_core::link_life::{OpenRetry, RetryPace};

        const NOW_US: u64 = 3_000;
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        // What the dial role's life answers once the face it stood by for is gone, its link come
        // up first when `came_up`, and where the life stands then.
        let after = |life: UnicastLink, admits: Option<bool>, came_up: bool| {
            let mut faces = standing_by_beside_a_handshake(&local, &node, life, admits);
            if came_up {
                let handshaking = LinkPhase::Handshaking {
                    row: 0,
                    deadline_us: 0,
                };
                assert_eq!(
                    faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false),
                    LinkInput::Established,
                    "admitting {admits:?}: the link stood by for comes up"
                );
            }
            assert!(faces.drop_face(&(), 1).is_some());
            let read = faces.read_face(&(), 0, 100, NOW_US, &mut None, &mut None);
            let face = faces.face_mut(0).expect("the dial role's face");
            let answered = face.life.input(read.input, NOW_US);
            (answered, face.life.phase())
        };
        let at_the_first = || {
            life_in(&[
                LinkInput::Open,
                LinkInput::DialMade,
                LinkInput::HandshakeBegun,
            ])
        };

        for admits in [None, Some(true), Some(false)] {
            let (free, _) = after(handshaking_at_the_last(OpenRetry::Once), admits, true);
            assert_eq!(
                free.dial(),
                Some(0),
                "CONTROL, admitting {admits:?}: a node a link reached and lost is dialled at once"
            );

            let (on, phase) = after(at_the_first(), admits, false);
            assert_eq!(
                on.dial(),
                Some(1),
                "admitting {admits:?}: the walk goes on to the next endpoint"
            );
            assert_eq!(phase, LinkPhase::Dialing { row: 1 });

            let (once, phase) = after(handshaking_at_the_last(OpenRetry::Once), admits, false);
            assert_eq!(
                once.dial(),
                None,
                "admitting {admits:?}: an open tried once dials no endpoint again"
            );
            assert!(
                once.ends_session(),
                "admitting {admits:?}: and ends the session, its one try counted"
            );
            assert_eq!(phase, LinkPhase::Closed);

            let (paced, phase) = after(handshaking_at_the_last(OpenRetry::Endless), admits, false);
            assert_eq!(
                paced.dial(),
                None,
                "admitting {admits:?}: no endpoint is dialled before the pace's wait"
            );
            assert!(
                paced.backs_off() && !paced.ends_session(),
                "admitting {admits:?}: a retry that lasts waits"
            );
            assert_eq!(
                phase,
                LinkPhase::Backoff {
                    until_us: NOW_US + u64::from(RetryPace::FIRST_MS) * 1000,
                },
                "admitting {admits:?}: its pace's first wait, from when the node was read"
            );
        }
    }

    /// A handshake that ended names the Close this end staged, else the end of its task, else
    /// the deadline it is given up at; ending the link's task is what makes it the second.
    #[test]
    fn a_handshake_end_names_the_close_the_task_end_or_the_deadline() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let opening = |session| Link::Placed(wire(&local, session, false, false));
        let closed = Session {
            closed: Some(CloseReason::Generic),
            ..session(false, None)
        };
        let mut faces = supervisor(opening(closed), 1);
        assert_eq!(
            faces.handshake_end(0),
            HandshakeEnd::Closed(CloseReason::Generic)
        );
        faces.put_link(0, opening(session(false, None)));
        assert_eq!(faces.handshake_end(0), HandshakeEnd::NoAnswerInTime);
        faces.abort_link(0);
        assert_eq!(faces.handshake_end(0), HandshakeEnd::Ended);
        faces.put_link(0, Link::Idle);
        faces.abort_link(0);
        assert_eq!(faces.handshake_end(0), HandshakeEnd::Ended, "no link");
        faces.abort_link(9);
        assert_eq!(
            faces.handshake_end(9),
            HandshakeEnd::Ended,
            "past the table"
        );
    }

    /// The node a face that stands by holds in these tests.
    fn held_node() -> SessionZid {
        SessionZid::new(&[7, 1]).expect("a zid")
    }

    /// The dial role's face, at the first place.
    fn dial(faces: &Supervised<Net>) -> &TestFace {
        faces
            .face(0)
            .expect("the dial role's face holds the first place")
    }

    /// The table takes a face only at a free place within it, never at the dial role's, and
    /// gives up no face at the dial role's place.
    #[test]
    fn the_table_takes_no_face_past_its_room_and_never_gives_up_the_dial_role() {
        let mut faces = supervisor(Link::Idle, 2);
        let face = |id| TestFace {
            life: idle_life(),
            id,
            link: Link::Idle,
        };
        assert!(faces.place_face(1, face(1)).is_ok());
        assert!(matches!(
            faces.place_face(2, face(2)),
            Err(TestFace { id: 2, .. })
        ));
        assert!(
            matches!(faces.place_face(1, face(3)), Err(TestFace { id: 3, .. })),
            "a place a face holds"
        );
        assert!(
            matches!(faces.place_face(0, face(4)), Err(TestFace { id: 4, .. })),
            "the dial role's place"
        );
        assert!(
            faces.drop_face(&(), 0).is_none(),
            "the dial role's face stays"
        );
        assert!(faces.drop_face(&(), 2).is_none(), "past the table");
        assert_eq!(faces.drop_face(&(), 1), Some(1));
        assert!(faces.drop_face(&(), 1).is_none(), "the place is free");
        assert_eq!(faces.next_face_id(), 1);
        faces.advance_face_id();
        assert_eq!(faces.next_face_id(), 2);
    }

    /// A face keeps its place while a face before it is taken out, and the next face takes the
    /// free place it was put at: no face moves. Turned red by a table that closes the gap a face
    /// left (the faces after it moved down a place).
    #[test]
    fn a_face_keeps_its_place_while_another_is_taken_out() {
        let mut faces = supervisor(Link::Idle, 4);
        let face = |id| TestFace {
            life: idle_life(),
            id,
            link: Link::Idle,
        };
        assert!(faces.place_face(1, face(1)).is_ok());
        assert!(faces.place_face(2, face(2)).is_ok());
        assert_eq!(faces.held(), 3);
        assert_eq!(faces.drop_face(&(), 1), Some(1));
        assert_eq!(faces.face(2).map(|face| face.id), Some(2), "it stays");
        assert!(faces.face(1).is_none());
        assert_eq!(faces.held(), 2);
        assert!(faces.place_face(1, face(3)).is_ok());
        let placed: Vec<(usize, FaceId)> = faces.placed().map(|(at, face)| (at, face.id)).collect();
        assert_eq!(placed, [(0, 100), (1, 3), (2, 2)]);
        assert_eq!(faces.places(), 4);
    }

    /// The texts of a session lent `dials` rows to dial and `listens` to listen on, in a test's
    /// own memory, none written.
    fn lent_texts(dials: usize, listens: usize) -> EndpointTexts {
        use core::ptr::NonNull;
        use wz_session_core::bounded::Arena;

        const BYTES: usize = 4096;
        #[repr(C, align(16))]
        struct Memory([u8; BYTES]);

        let memory: &'static mut Memory = Box::leak(Box::new(Memory([0; BYTES])));
        // SAFETY: the memory is leaked, so it outlives the arena and every row it lends; it is
        // aligned as an arena's spans start, BYTES long, and used by nothing else.
        let mut arena = unsafe { Arena::over(NonNull::from(memory).cast::<u8>(), BYTES) };
        EndpointTexts::over(
            arena.lend(dials).expect("the memory holds the dial rows"),
            arena
                .lend(listens)
                .expect("the memory holds the listen rows"),
        )
    }

    /// The texts of a session that dials `dials` and listens on `listens`, as an open writes
    /// them.
    fn texts(dials: &[&str], listens: &[&str]) -> EndpointTexts {
        let mut texts = lent_texts(dials.len(), listens.len());
        for text in dials {
            texts.write_dial(text).expect("a row for each");
        }
        for text in listens {
            texts.write_listen(text).expect("a row for each");
        }
        texts
    }

    /// An endpoint reads as the row its dial or its port names, or as its own text; a row past
    /// the last reads empty.
    #[test]
    fn an_endpoint_reads_from_its_row_or_its_own_text() {
        let texts = texts(&["udp/10.0.0.1:7447"], &["tcp/0.0.0.0:7447"]);
        assert_eq!(DialEndpoint::Listed(0).text(&texts), "udp/10.0.0.1:7447");
        assert_eq!(
            DialEndpoint::Listed(1).text(&texts),
            "",
            "past the dial rows"
        );
        #[cfg(feature = "listen")]
        {
            assert_eq!(DialEndpoint::Port(0).text(&texts), "tcp/0.0.0.0:7447");
            assert_eq!(
                DialEndpoint::Port(1).text(&texts),
                "",
                "past the listen rows"
            );
            assert_eq!(
                DialEndpoint::Named(LocatorText::try_from("tcp/1.2.3.4:1").expect("a row"), None)
                    .text(&texts),
                "tcp/1.2.3.4:1"
            );
        }
    }

    /// A build that takes no port and dials no face beside the dial role's names an endpoint by
    /// its row alone, so a dial, a link and the endpoint a dial hands over carry a word and no
    /// text. Turned red by a variant that holds a text left in that build.
    #[cfg(not(feature = "listen"))]
    #[test]
    fn an_endpoint_of_a_build_that_only_dials_is_a_row() {
        assert_eq!(
            core::mem::size_of::<DialEndpoint>(),
            core::mem::size_of::<usize>()
        );
        assert!(core::mem::size_of::<Option<DialEndpoint>>() <= 2 * core::mem::size_of::<usize>());
        assert_eq!(
            core::mem::size_of::<DialNamed>(),
            0,
            "a dial of such a build holds nothing of its endpoint"
        );
    }

    /// Where the tables take their memory on use, a role's texts take no memory before its first
    /// text and then the rows the session counted, past which a text is refused as full; a role
    /// that names no endpoint takes none, and the texts read as the lent rows' do. Turned red by
    /// rows taken when the texts are made or by the other role's text, a text written past the
    /// count, or a refused text that takes the rows.
    #[test]
    fn on_use_texts_take_their_rows_at_the_first_written_and_no_more() {
        let mut texts = EndpointTexts::counted(2, 0);
        assert!(!texts.dial.holds_rows() && !texts.listen.holds_rows());
        let long = "a".repeat(caps::MAX_LOCATOR_LEN + 1);
        assert_eq!(
            texts.write_dial(&long),
            Err(EndpointTextRefused::TooLong { len: long.len() })
        );
        assert!(!texts.dial.holds_rows(), "a refused text takes no rows");
        assert_eq!(texts.write_dial("udp/10.0.0.1:7447"), Ok(0));
        assert!(
            texts.dial.holds_rows(),
            "the first text takes its role's rows"
        );
        assert!(!texts.listen.holds_rows(), "and none of the other role's");
        assert_eq!(texts.write_dial("tcp/10.0.0.2:7447"), Ok(1));
        assert_eq!(
            texts.write_dial("tcp/10.0.0.3:7447"),
            Err(EndpointTextRefused::Full),
            "past the count"
        );
        assert_eq!(
            texts.write_listen("tcp/0.0.0.0:7447"),
            Err(EndpointTextRefused::Full),
            "a role that names no endpoint"
        );
        assert!(!texts.listen.holds_rows());
        assert_eq!(texts.dials(), 2);
        assert_eq!(DialEndpoint::Listed(1).text(&texts), "tcp/10.0.0.2:7447");
        assert_eq!(texts.listen_text(0), "");
    }

    /// A text is written in the next row and answered with its place; one longer than a row is
    /// refused by its length, and one past the rows the open lent as full, neither taking a row.
    #[test]
    fn an_endpoint_text_takes_the_next_row_or_is_refused() {
        let mut texts = lent_texts(2, 1);
        assert_eq!(texts.write_dial("udp/10.0.0.1:7447"), Ok(0));
        assert_eq!(texts.write_dial("tcp/10.0.0.2:7447"), Ok(1));
        assert_eq!(
            texts.write_dial("tcp/10.0.0.3:7447"),
            Err(EndpointTextRefused::Full),
            "past the rows lent"
        );
        assert_eq!(texts.dials(), 2);
        assert_eq!(texts.dial_text(1), "tcp/10.0.0.2:7447");
        let long = "a".repeat(caps::MAX_LOCATOR_LEN + 1);
        assert_eq!(
            texts.write_listen(&long),
            Err(EndpointTextRefused::TooLong { len: long.len() })
        );
        assert_eq!(texts.listens(), 0, "a refused text takes no row");
        let exact = "a".repeat(caps::MAX_LOCATOR_LEN);
        assert_eq!(
            texts.write_listen(&exact),
            Ok(0),
            "a text of a row's length fits"
        );
    }

    /// A read asks each port for its wait when it waits, not once when the port opened: a port
    /// that gives none now is looked at again after a bounded sleep. Turned red by a wait read
    /// once at the listen and kept.
    #[cfg(feature = "listen")]
    #[test]
    fn a_read_asks_each_port_for_its_wait_at_each_wait() {
        let mut faces = supervisor(Link::Idle, 1);
        faces
            .listen(
                Locator::tcp(core::net::SocketAddr::from(([0, 0, 0, 0], 7447))),
                None,
            )
            .expect("a port");
        match faces.idle_wait(&(), 10_000, &mut || 0u64, [], None) {
            IdleWait::Input { on, us, .. } => {
                assert_eq!(on, [LinkWait::input(WaitOn::Socket(7))]);
                assert_eq!(us, 10_000);
                faces.waited(IdleWait::on(on, us));
            }
            _ => panic!("the port's wait"),
        }
        assert!(matches!(
            faces.idle_wait(&(), 10_000, &mut || 0u64, [], None),
            IdleWait::Sleep(1_000)
        ));
    }

    /// A read's sleep ends at the face's own time to the microsecond: a face backing off until
    /// 5,000 µs, read at 1,500 µs, is slept on for 3,500 µs, neither short of it (a sleep that ends
    /// early only to sleep again) nor past it. CONTROL: the face backs off until 5,000 µs. Turned
    /// red by a bound rounded to whole milliseconds on its way to the wait.
    #[test]
    fn a_reads_sleep_ends_at_the_faces_time_to_the_microsecond() {
        let mut faces = supervisor(Link::Idle, 1);
        set_life(&mut faces, backing_off());
        assert_eq!(
            faces.face(0).map(|face| face.life.phase()),
            Some(LinkPhase::Backoff { until_us: 5_000 }),
            "CONTROL: backing off"
        );
        let wait = faces.idle_wait(&(), 10_000, &mut || 1_500u64, [], None);
        assert!(
            matches!(wait, IdleWait::Sleep(3_500)),
            "the sleep is the 3,500 µs left of the backoff"
        );
    }

    /// A read sleeps to the end of a wait to dial again, and to the next look of a dial under way
    /// when its deadline is later, and reads the clock once at most however often its faces need
    /// the time; a face standing by gives no time, and its read takes none from the clock. A link
    /// holding input makes no wait. The reads are counted for each read alone. Turned red by a
    /// wake read off the link and not off the face's life, or by a read that asks the clock again
    /// at each use of the time.
    #[test]
    fn a_read_sleeps_to_the_next_dial_and_does_not_wait_on_held_input() {
        let reads = Cell::new(0u32);
        let mut now = || {
            reads.set(reads.get() + 1);
            1_000u64
        };
        // The wait one read makes, and how often that read asked the clock.
        let mut read = |faces: &mut Supervised<Net>| {
            reads.set(0);
            let wait = faces.idle_wait(&(), 10_000, &mut now, [], None);
            (wait, reads.get())
        };
        let mut faces = supervisor(Link::Idle, 1);
        set_life(&mut faces, backing_off());
        assert_eq!(
            faces.face(0).map(|face| face.life.phase()),
            Some(LinkPhase::Backoff { until_us: 5_000 })
        );
        assert!(
            matches!(read(&mut faces), (IdleWait::Sleep(4_000), 1)),
            "a face waiting to dial again"
        );
        faces.put_dial(0, dialing(None));
        set_life(
            &mut faces,
            life_in(&[LinkInput::Open, LinkInput::DialPending]),
        );
        assert!(
            matches!(read(&mut faces), (IdleWait::Sleep(1_000), 1)),
            "a dial under way is looked at again on the next look, its deadline being later"
        );
        #[cfg(feature = "listen")]
        {
            faces.put_link(0, Link::Idle);
            set_life(&mut faces, standing_by());
            assert!(
                matches!(read(&mut faces), (IdleWait::None, 0)),
                "a face standing by reads no clock"
            );
        }

        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        faces.put_link(
            0,
            Link::Placed(wire(&local, session(true, None), true, false)),
        );
        assert!(faces.holds_input());
        assert!(
            matches!(read(&mut faces), (IdleWait::None, _)),
            "a link that holds input"
        );
    }

    /// A face whose row is lent to a step on another thread is passed over by a read's wait and by
    /// its look at held input: its input and what its link holds are that step's. What is waited on
    /// beside the links (a group's input) is waited on still. CONTROL: the same face, not lent, is
    /// waited on, and its held input makes no wait. Turned red by a wait that reads a lent row
    /// (`RowsLent::holds` unread in `LinkSupervisor::idle_wait`).
    #[test]
    fn a_lent_face_is_passed_over_by_the_wait_and_the_look_at_held_input() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let group = LinkWait::input(WaitOn::Socket(9));
        let (none, lent) = ([0u64], [1u64]);
        let mut faces = supervisor(
            Link::Placed(waited_wire(&local, WaitOn::Socket(3), false)),
            1,
        );
        let wait_with = |faces: &mut Supervised<Net>, rows: &[u64]| {
            let Supervised {
                links, room, table, ..
            } = faces;
            links.idle_wait(
                room,
                WaitedFaces::beside(&*table, LentRows::of(rows)),
                10,
                &mut || 0u64,
                [group],
                None,
            )
        };
        let wait = wait_with(&mut faces, &none);
        assert!(
            matches!(wait, IdleWait::Input { ref on, .. } if *on == [LinkWait::input(WaitOn::Socket(3)), group]),
            "CONTROL: the face not lent is waited on"
        );
        faces.waited(wait);
        let wait = wait_with(&mut faces, &lent);
        assert!(
            matches!(wait, IdleWait::Input { ref on, .. } if *on == [group]),
            "a lent face gives the wait no entry"
        );
        faces.waited(wait);
        faces.put_link(
            0,
            Link::Placed(wire(&local, session(true, None), true, false)),
        );
        let wait = wait_with(&mut faces, &none);
        assert!(
            matches!(wait, IdleWait::None),
            "CONTROL: held input makes no wait"
        );
        faces.waited(wait);
        let wait = wait_with(&mut faces, &lent);
        assert!(
            matches!(wait, IdleWait::Input { ref on, .. } if *on == [group]),
            "a lent face's held input ends no wait"
        );
        faces.waited(wait);
    }

    /// A read waits on each link's handle, for its input, and for its room as well while it owes
    /// its stack a write; what is waited on beside the links (a group's input) follows them.
    /// Turned red by a link that owes and is waited on for its input alone, or one that does not
    /// owe and wakes its owner on room.
    #[test]
    fn a_read_waits_on_each_links_handle_and_on_its_room_while_it_owes() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let group = LinkWait::input(WaitOn::Socket(9));
        for (owes, first) in [
            (false, LinkWait::input(WaitOn::Socket(3))),
            (true, LinkWait::input_or_room(WaitOn::Socket(3))),
        ] {
            let mut faces = supervisor(
                Link::Placed(waited_wire(&local, WaitOn::Socket(3), owes)),
                1,
            );
            match faces.idle_wait(&(), 10_000, &mut || 0u64, [group], None) {
                IdleWait::Input { on, us, .. } => {
                    assert_eq!(on, [first, group], "owes {owes}");
                    assert_eq!(us, 10_000);
                }
                _ => panic!("a wait on the link and the group"),
            }
        }
    }

    /// A link whose reader owes it answers it had no room for is waited on for its input as well
    /// as its room: its read goes on while it owes, so input it is sent wakes its owner as room
    /// does. One whose reader stopped reading it, the Requests it read past what it owes filling
    /// what the reader keeps, is waited on for its room alone: its input stays unread, and a wait
    /// on it would end at once. CONTROL: the same link owing nothing is waited on for its input
    /// alone. Turned red by a link that owes waited on for its room alone, under which two sessions
    /// that each owe the other a few answers wait for the room only the other's read makes, or by a
    /// stopped link waited on for the input it leaves unread.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_link_owed_answers_is_waited_on_for_its_input_and_its_room() {
        let on = WaitOn::Socket(3);
        for (owed, stopped, waited) in [
            (false, false, LinkWait::input(on)),
            (true, false, LinkWait::input_or_room(on)),
            (true, true, LinkWait::room(on)),
        ] {
            let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
            let end = Rc::new(HeldEnd::default());
            let row = site_face_row(Some(held_parts(&aborted, &ended)), &end);
            // SAFETY: the row is never let go of, so it outlives every read of the link.
            let link = Link::Placed(unsafe { PlacedLink::new(row, Some(on), Some(on)) });
            let face = SiteFace {
                id: 100,
                link,
                life: idle_life(),
            };
            let mut faces: Supervised<Net, SiteFace> =
                Supervised::new(Net, face, 1, 2).expect("the heap holds two waits");
            row.site.facts().tell(ReadFacts {
                waits_for_room: owed,
                reads_stopped: stopped,
                ..ReadFacts::default()
            });
            match faces.idle_wait(&(), 10_000, &mut || 0u64, [], None) {
                IdleWait::Input { on: asked, .. } => {
                    assert_eq!(asked, [waited], "owed {owed}, stopped {stopped}");
                }
                _ => panic!("a wait on the link (owed {owed}, stopped {stopped})"),
            }
        }
    }

    /// A wait tells each link its owner waits on whether it found input in the link's stack, and a
    /// move tells each that its stack is read again; a link that waits in its own loop is told
    /// nothing, nor is any link by a read that made no wait. Turned red by a wait that tells a link
    /// it found nothing in that it found input (each link read at every step again), by one that
    /// tells a link it found input in that it found none (its input not read until a move), by a
    /// move that leaves a link quiet (a stack a run of steps without a wait passed over not read
    /// again), or by a link of its own loop told it is quiet.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn a_wait_tells_each_waited_link_what_it_found_and_a_move_reads_them_all() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let waited = |session: Session, on: WaitOn| -> TestLink {
            let task = local.spawn_local(async { DriverOutcome::Terminated });
            Link::Placed(wire_over(session, task, Waited { on, owes: false }))
        };
        let (found, empty, own) = (
            session(true, None),
            session(true, None),
            session(true, None),
        );
        let (found_seen, empty_seen, own_seen) =
            (found.seen.clone(), empty.seen.clone(), own.seen.clone());
        let mut faces = supervisor(waited(found, WaitOn::Socket(3)), 3);
        let empty = TestFace {
            life: idle_life(),
            id: 1,
            link: waited(empty, WaitOn::Socket(4)),
        };
        assert!(faces.place_face(1, empty).is_ok());
        let own = TestFace {
            life: idle_life(),
            id: 2,
            link: Link::Placed(wire(&local, own, false, false)),
        };
        assert!(faces.place_face(2, own).is_ok());
        let seen = || (found_seen.get(), empty_seen.get(), own_seen.get());

        faces.waited(IdleWait::None);
        faces.waited(IdleWait::Sleep(1_000));
        assert_eq!(
            seen(),
            (None, None, None),
            "a read that made no wait tells nothing"
        );
        faces.waited(IdleWait::on(
            vec![LinkWait::input(WaitOn::Socket(3))],
            10_000,
        ));
        assert_eq!(
            seen(),
            (Some(true), Some(false), None),
            "the link found ready reads its stack, the other not, and the own loop's is not told"
        );
        faces.links_moved();
        assert_eq!(
            seen(),
            (Some(true), Some(true), None),
            "a move reads every waited link's stack again"
        );
    }

    /// A read with more to wait on than the open reserved room for waits on what fits and looks
    /// again at once, and the buffer is not grown: what did not fit is looked at after a bound of
    /// a millisecond, not missed for the whole wait. CONTROL: the same read with room for both
    /// waits on both for as long as it was asked. Turned red by a wait past the room that grows the
    /// buffer, or by one dropped without bounding the wait.
    #[test]
    fn a_read_past_its_reserved_room_looks_again_and_grows_nothing() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let first = LinkWait::input(WaitOn::Socket(3));
        let group = LinkWait::input(WaitOn::Socket(9));
        for (room, waited, us) in [(2, vec![first, group], 10_000), (1, vec![first], 1_000)] {
            let link = Link::Placed(waited_wire(&local, WaitOn::Socket(3), false));
            let mut faces: Supervised<Net> = Supervised::new(
                Net,
                TestFace {
                    id: 100,
                    link,
                    life: idle_life(),
                },
                1,
                room,
            )
            .expect("the heap holds the waits");
            match faces.idle_wait(&(), 10_000, &mut || 0u64, [group], None) {
                IdleWait::Input { on, us: bound, .. } => {
                    assert_eq!(on, waited, "room {room}");
                    assert_eq!(bound, us, "room {room}");
                    assert_eq!(on.capacity(), room, "the buffer is not grown");
                }
                _ => panic!("a wait on the link, room {room}"),
            }
        }
    }

    /// What a publish that waits for a slot waits on is each link that owes its stack a write, for
    /// its input and its room, and gathering it allocates nothing: it lies in the publishing
    /// thread's frame. CONTROL: a link that owes nothing is not in it. Turned red by waits
    /// gathered into a buffer of the heap.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_publish_gathers_the_links_owing_a_write_without_allocating() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let mut faces = supervisor(
            Link::Placed(waited_wire(&local, WaitOn::Socket(3), true)),
            3,
        );
        let quiet = TestFace {
            life: idle_life(),
            id: 1,
            link: Link::Placed(waited_wire(&local, WaitOn::Socket(4), false)),
        };
        assert!(faces.place_face(1, quiet).is_ok());
        let owing = TestFace {
            life: idle_life(),
            id: 2,
            link: Link::Placed(waited_wire(&local, WaitOn::Socket(5), true)),
        };
        assert!(faces.place_face(2, owing).is_ok());
        let (waits, made) = crate::table_tests::allocations(|| faces.owing_waits());
        assert_eq!(made, 0, "gathering the waits allocates nothing");
        let owe = [
            LinkWait::input_or_room(WaitOn::Socket(3)),
            LinkWait::input_or_room(WaitOn::Socket(5)),
        ];
        assert_eq!(
            *waits,
            owe[..OwingWaits::ROWS.min(owe.len())],
            "the links that owe, for their input and their room"
        );
    }

    /// More links owing a write than [`OwingWaits`] holds, each keeping its rest in its own slot,
    /// fill the waits from the first that owes, the wait being for the first, and the rest are left
    /// to the write after it. Turned red by a gathering that names the excess as a fault or loses the
    /// first link that owes.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn more_links_owing_than_the_waits_hold_keep_the_first() {
        // One place past the waits, which a build of many faces holds more of than the default
        // table has places.
        const PAST: usize = OwingWaits::ROWS.saturating_add(1);
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let past = PAST;
        let mut faces = supervisor_of::<PAST>(
            Link::Placed(waited_wire(&local, WaitOn::Socket(3), true)),
            past,
        );
        for id in 1..past {
            let owing = TestFace {
                life: idle_life(),
                id: FaceId::try_from(id).unwrap_or(FaceId::MAX),
                link: Link::Placed(waited_wire(&local, WaitOn::Socket(3 + id), true)),
            };
            assert!(faces.place_face(id, owing).is_ok(), "room for each face");
        }
        let waits = faces.owing_waits();
        assert_eq!(waits.len(), OwingWaits::ROWS, "as many as the room holds");
        assert_eq!(
            waits.first(),
            Some(&LinkWait::input_or_room(WaitOn::Socket(3))),
            "the first link that owes"
        );
    }

    /// A wait on links is the stack's for the whole time, and leaves in its buffer what the stack
    /// found ready: every entry, for a stack that cannot tell. Turned red by a wait that bounds
    /// the links' wait short of its time.
    #[test]
    fn a_wait_on_links_is_the_stacks_for_the_whole_time() {
        let link = LinkWait::input(WaitOn::Socket(3));
        let asked = Asked::default();
        let mut wait = IdleWait::on(vec![link], 10_000);
        wait.wait(&asked, |_| panic!("no sleep"));
        assert_eq!(asked.entries.load(Ordering::Relaxed), 1);
        assert_eq!(asked.us.load(Ordering::Relaxed), 10_000);
        assert!(matches!(wait, IdleWait::Input { ref on, .. } if *on == [link]));
    }

    /// A wait asks its stack which entries were ready only in a build that reads them (`listen`
    /// or `group`), and leaves those alone in its buffer; a build without either asks for the
    /// plain wait and leaves the buffer as it was made. Turned red by an arm that asks the other
    /// call, or a build without ports that cuts its buffer to what was found ready.
    #[test]
    fn a_wait_asks_which_entries_were_ready_only_where_they_are_read() {
        /// Counts each kind of wait; its stack finds nothing ready.
        #[derive(Default)]
        struct Counted {
            plain: core::sync::atomic::AtomicU32,
            ready: core::sync::atomic::AtomicU32,
        }

        impl LinkWaits for Counted {
            type Wake = crate::session_drive::StackWake;

            fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {
                self.plain.fetch_add(1, Ordering::Relaxed);
            }

            fn wait_ready(&self, _on: &mut [LinkWait], _timeout_us: u64) -> usize {
                self.ready.fetch_add(1, Ordering::Relaxed);
                0
            }

            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }
        }

        let link = LinkWait::input(WaitOn::Socket(3));
        let stack = Counted::default();
        let mut wait = IdleWait::on(vec![link], 10_000);
        wait.wait(&stack, |_| panic!("no sleep"));
        let found = wait.found().to_vec();
        let IdleWait::Input { on, .. } = wait else {
            panic!("the wait keeps its buffer");
        };
        assert_eq!(on, [link], "CONTROL: the buffer kept whole");
        let asked = (
            stack.plain.load(Ordering::Relaxed),
            stack.ready.load(Ordering::Relaxed),
        );
        if cfg!(any(feature = "listen", feature = "group")) {
            assert_eq!(asked, (0, 1), "the wait that tells what was ready");
            assert!(found.is_empty(), "nothing was found ready");
        } else {
            assert_eq!(asked, (1, 0), "the plain wait");
            assert_eq!(found, [link], "every entry, as it was made");
        }
    }

    /// A wait keeps its buffer whole and names the entries its stack found ready, so the same
    /// buffer serves the next wait on it whole: what a read that leads the session's reads waits on
    /// across its passes.
    ///
    /// # Control
    ///
    /// The entry found ready is named. A wait that cut its buffer to what it found reds the
    /// buffer's length, and the second wait would wait on one entry.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn a_wait_keeps_its_buffer_whole_for_the_next_wait_on_it() {
        /// Finds the last entry ready at its first wait, and nothing after.
        #[derive(Default)]
        struct LastOnce {
            waits: core::sync::atomic::AtomicU32,
        }

        impl LinkWaits for LastOnce {
            type Wake = crate::session_drive::StackWake;

            fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {}

            fn wait_ready(&self, on: &mut [LinkWait], _timeout_us: u64) -> usize {
                if self.waits.fetch_add(1, Ordering::Relaxed) > 0 {
                    return 0;
                }
                let last = on.len().saturating_sub(1);
                on.swap(0, last);
                1
            }

            fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
                true
            }
        }

        let first = LinkWait::input(WaitOn::Socket(3));
        let last = LinkWait::input(WaitOn::Socket(5));
        let stack = LastOnce::default();
        let mut wait = IdleWait::on(vec![first, last], 10_000);
        assert_eq!(wait.found(), [first, last], "every entry before the wait");
        wait.wait(&stack, |_| panic!("no sleep"));
        assert_eq!(wait.found(), [last], "CONTROL: the entry found ready");
        assert!(
            matches!(wait, IdleWait::Input { ref on, .. } if on.len() == 2),
            "the buffer kept whole"
        );
        wait.wait(&stack, |_| panic!("no sleep"));
        assert!(wait.found().is_empty(), "the next wait found nothing");
        assert!(
            matches!(wait, IdleWait::Input { ref on, .. } if on.len() == 2),
            "and waited on both"
        );
    }

    /// The looks at a port a test of `accept_at` makes, its port asked only when ready as
    /// `when_ready` says: one before any wait, three after a wait that found nothing ready, three
    /// after one whose stack cannot tell. How often the port was asked.
    #[cfg(feature = "listen")]
    fn asks_of_a_port(when_ready: bool) -> u32 {
        let asked = Rc::new(Cell::new(0));
        let mut faces: Supervised<Ports> = Supervised::new(
            Ports(asked.clone(), when_ready),
            TestFace {
                life: idle_life(),
                id: 100,
                link: Link::Idle,
            },
            1,
            2,
        )
        .expect("the heap holds two waits");
        faces
            .listen(
                Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                None,
            )
            .expect("the port is bound");
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        let mut wait = faces.idle_wait(&(), 10_000, &mut || 0u64, [], None);
        assert!(
            matches!(wait, IdleWait::Input { ref on, .. } if *on == [LinkWait::input(WaitOn::Socket(9))]),
            "the read waits on the port"
        );
        wait.wait(&NoneReady, |_| panic!("no sleep"));
        faces.waited(wait);
        for _ in 0..3 {
            assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        }
        let mut wait = faces.idle_wait(&(), 10_000, &mut || 0u64, [], None);
        wait.wait(&crate::session_drive::NoWaits, |_| panic!("no sleep"));
        faces.waited(wait);
        for _ in 0..3 {
            assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        }
        asked.get()
    }

    /// A port asked only when ready is asked for a connection once before any wait names it, and
    /// after that only once a wait found it ready, until it answers that it has none: a step a
    /// batch asks the stack nothing. CONTROL: a port that is not so is asked at every look.
    /// Turned red by a step that asks every port (the readiness test taken out of `accept_at`),
    /// or a wait that marks a port it did not find ready.
    #[cfg(feature = "listen")]
    #[test]
    fn a_port_is_asked_for_a_connection_only_after_a_wait_found_it_ready() {
        assert_eq!(
            asks_of_a_port(true),
            2,
            "once before any wait, none after a wait that found nothing, once after one that did"
        );
        assert_eq!(asks_of_a_port(false), 7, "CONTROL: asked at every look");
    }

    /// The ports are held in the rows the open counted for them: a port in a row past them is
    /// refused for want of a row, and the ports listened on before it stay; a count asked once the
    /// session listens leaves the rows it holds. Each port names a row of its own, since a port
    /// listened on again in its row takes that row's place. CONTROL: each port the rows hold is
    /// listened on. Turned red by a column that grows past its count (`LinkSupervisor::listen`
    /// pushing with no row checked), or a count that is not kept or is taken anew under the ports
    /// (`LinkSupervisor::count_ports`).
    #[cfg(feature = "listen")]
    #[test]
    fn a_port_past_the_rows_the_open_counted_is_refused() {
        let mut faces: Supervised<Ports> = Supervised::new(
            Ports(Rc::new(Cell::new(0)), true),
            TestFace {
                life: idle_life(),
                id: 100,
                link: Link::Idle,
            },
            1,
            2,
        )
        .expect("the heap holds two waits");
        let at = || Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)));
        faces.links.count_ports(2);
        assert_eq!(
            faces.links.listen(at(), "", 0, None),
            Ok(()),
            "CONTROL: the first port"
        );
        faces.links.count_ports(1);
        assert_eq!(
            faces.links.listen(at(), "", 1, None),
            Ok(()),
            "CONTROL: the second port"
        );
        assert_eq!(
            faces.links.listen(at(), "", 2, None),
            Err(LinkOpenError::Exhausted),
            "a third port has no row"
        );
        assert_eq!(faces.links.listening().count(), 2, "the two ports stay");
    }

    /// A port asked only when ready is asked for a connection once a read bounded at nothing found
    /// it ready, as after any wait: the read looks at it for no time. CONTROL: a wait that found
    /// nothing leaves it unasked. Turned red by a read bounded at nothing that makes no wait,
    /// after which a program that steps so never asks the port again.
    #[cfg(feature = "listen")]
    #[test]
    fn a_port_a_read_bounded_at_nothing_found_ready_is_asked() {
        let asked = Rc::new(Cell::new(0));
        let mut faces: Supervised<Ports> = Supervised::new(
            Ports(asked.clone(), true),
            TestFace {
                life: idle_life(),
                id: 100,
                link: Link::Idle,
            },
            1,
            2,
        )
        .expect("the heap holds two waits");
        faces
            .listen(
                Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                None,
            )
            .expect("the port is bound");
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        let mut wait = faces.idle_wait(&(), 10_000, &mut || 0u64, [], None);
        wait.wait(&NoneReady, |_| panic!("no sleep"));
        faces.waited(wait);
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(
            asked.get(),
            1,
            "CONTROL: asked once before any wait, and not after one that found nothing"
        );
        let port = LinkWait::input(WaitOn::Socket(9));
        let mut look = faces.idle_wait(&(), 0, &mut || 0u64, [], None);
        assert!(
            matches!(look, IdleWait::Input { ref on, us: 0, .. } if *on == [port]),
            "a read bounded at nothing looks at the port for no time"
        );
        look.wait(&crate::session_drive::NoWaits, |_| panic!("no sleep"));
        faces.waited(look);
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 2, "the port the look found ready is asked");
    }

    /// A port asked only when ready that the read has no room to wait on is asked at every look:
    /// no wait can find it ready, and the read does not grow its buffer for it. CONTROL: with room
    /// for its wait, a wait that found nothing ready leaves it unasked
    /// (`a_port_is_asked_for_a_connection_only_after_a_wait_found_it_ready`). Turned red by a port
    /// left to a wait the read made no room for, which is then never asked.
    #[cfg(feature = "listen")]
    #[test]
    fn a_port_its_read_has_no_room_to_wait_on_is_asked_at_every_look() {
        let asked = Rc::new(Cell::new(0));
        let mut faces: Supervised<Ports> = Supervised::new(
            Ports(asked.clone(), true),
            TestFace {
                life: idle_life(),
                id: 100,
                link: Link::Idle,
            },
            1,
            0,
        )
        .expect("the heap holds no wait");
        faces
            .listen(
                Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                None,
            )
            .expect("the port is bound");
        let wait = faces.idle_wait(&(), 10_000, &mut || 0u64, [], None);
        assert!(
            !matches!(wait, IdleWait::Input { .. }),
            "the read has no room to wait on the port"
        );
        faces.waited(wait);
        for _ in 0..3 {
            assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        }
        assert_eq!(asked.get(), 3, "the port is asked at every look");
    }

    /// The faces over [`LatePorts`] whose one port stands where `open` says, kept as port row 0,
    /// and the count of the asks for a connection made of it.
    #[cfg(feature = "listen")]
    fn late_port(open: &Rc<Cell<PortOpen>>) -> (Supervised<LatePorts>, Rc<Cell<u32>>) {
        let asked = Rc::new(Cell::new(0));
        let mut faces: Supervised<LatePorts> = Supervised::new(
            LatePorts(asked.clone(), open.clone()),
            TestFace {
                life: idle_life(),
                id: 100,
                link: Link::Idle,
            },
            1,
            2,
        )
        .expect("the heap holds two waits");
        faces
            .listen(
                Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                None,
            )
            .expect("the port is kept");
        (faces, asked)
    }

    /// A port whose open is under way is asked for no connection, and is a port to ask at every
    /// step, until its stack says it listens; from then it is asked as any port is. Turned red by
    /// a connection asked of a port that does not listen yet (the `opening` look taken out of
    /// `accept_at`), and by an under-way port left out of `ports_to_ask`, which a step whose
    /// links settled would then never ask again.
    #[cfg(feature = "listen")]
    #[test]
    fn a_port_under_way_is_asked_for_no_connection_until_it_listens() {
        let open = Rc::new(Cell::new(PortOpen::UnderWay));
        let (mut faces, asked) = late_port(&open);
        assert!(
            faces.ports_to_ask(),
            "a port under way is asked at every step"
        );
        for _ in 0..3 {
            assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        }
        assert_eq!(asked.get(), 0, "no connection is asked of a port under way");
        assert!(
            !faces.links.ports_listening(),
            "a port under way does not listen yet"
        );
        assert_eq!(faces.links.listening().count(), 0);
        open.set(PortOpen::Listening);
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 1, "CONTROL: a port that listens is asked");
        assert!(faces.listens());
        assert!(faces.links.ports_listening());
        assert_eq!(faces.links.listening().count(), 1);
    }

    /// A port whose open under way is refused is answered as refused, with its row and why, once,
    /// and kept, asked for nothing, until the session decides: let go of, the session holds no
    /// port. The CONTROL is a port whose stack says it listens when it is kept, which is never
    /// asked where it stands again: its stack's later word is not read as a refusal of its open.
    /// Turned red by a refused port answered as idle or broken, which the session would not judge,
    /// or asked again before the session decides, and by a listening port asked again.
    #[cfg(feature = "listen")]
    #[test]
    fn a_port_whose_open_is_refused_is_answered_refused_and_kept_until_let_go_of() {
        let open = Rc::new(Cell::new(PortOpen::UnderWay));
        let (mut faces, asked) = late_port(&open);
        open.set(PortOpen::Refused(LinkOpenError::Refused));
        assert!(matches!(
            faces.accept_at(0),
            Some(Accepted::Refused(0, LinkOpenError::Refused))
        ));
        assert!(
            matches!(faces.accept_at(0), Some(Accepted::Idle)),
            "answered once, then asked for nothing"
        );
        assert!(faces.listens(), "kept until the session decides");
        assert!(!faces.links.ports_listening());
        faces.links.let_go_port(0);
        assert!(faces.accept_at(0).is_none(), "the port is let go of");
        assert!(!faces.listens());
        assert_eq!(asked.get(), 0);

        let open = Rc::new(Cell::new(PortOpen::Listening));
        let (mut faces, asked) = late_port(&open);
        open.set(PortOpen::Refused(LinkOpenError::Refused));
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 1, "CONTROL: a port that listened is asked");
        assert!(faces.listens());
    }

    /// Ending the links lets every port go with them, one that listens and, with
    /// `listen-in-background`, one the open could not listen on and kept to listen on again, so
    /// a closed session holds no address bound. The CONTROL is each port held before the end.
    /// Turned red by an end of the links that leaves a port, or a port kept apart, held.
    #[cfg(feature = "listen")]
    #[test]
    fn ending_the_links_lets_every_port_go() {
        let open = Rc::new(Cell::new(PortOpen::Listening));
        let (mut faces, _asked) = late_port(&open);
        assert!(faces.listens(), "CONTROL: the port is held");
        faces.end_faces(&mut (), true, |_| {});
        assert!(!faces.listens(), "the port went with the links");
        assert!(faces.accept_at(0).is_none(), "no port is asked");

        #[cfg(feature = "listen-in-background")]
        {
            let pace = RetryPace::from(
                wz_session_core::link_life::OpenRetry::Endless,
                wz_session_core::link_life::PaceRule::PICO,
                0,
            );
            faces.links.listen_again_at(1, pace, 100);
            assert!(faces.listens(), "CONTROL: a port kept to listen on again");
            faces.end_faces(&mut (), true, |_| {});
            assert!(!faces.listens(), "the port kept apart went too");
            assert_eq!(faces.links.ports_again_us(), None);
        }
    }

    /// A port refused after the session listened on it and listened on again at a time is due
    /// then and not before, asked for nothing meanwhile, and the port the stack gives for it takes
    /// its place, keeping its pace while its open is under way and letting it go once it listens.
    /// The CONTROL is the port's place: one port the whole time. Turned red by a port listened on
    /// again pushed beside the refused one, a pace let go of before the port listens, a port due
    /// before its time, one asked for a connection while it waits, and one that has the session
    /// stepped at once while it waits (`ports_to_ask` answering for it).
    #[cfg(feature = "listen")]
    #[test]
    fn a_port_listened_on_again_is_due_at_its_time_and_takes_the_refused_ones_place() {
        let open = Rc::new(Cell::new(PortOpen::UnderWay));
        let (mut faces, asked) = late_port(&open);
        open.set(PortOpen::Refused(LinkOpenError::Refused));
        assert!(matches!(faces.accept_at(0), Some(Accepted::Refused(0, _))));
        assert_eq!(faces.links.port_pace(0), None, "refused for the first time");
        let pace = RetryPace::from(
            wz_session_core::link_life::OpenRetry::Endless,
            wz_session_core::link_life::PaceRule::PICO,
            0,
        );
        faces.links.listen_again_at(0, pace, 100);
        assert_eq!(faces.links.port_due_again(99), None);
        assert_eq!(faces.links.port_due_again(100), Some(0));
        assert_eq!(faces.links.ports_again_us(), Some(100));
        assert!(
            !faces.ports_to_ask(),
            "a port to listen on again is due at its time, not at every step"
        );
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(
            asked.get(),
            0,
            "no connection is asked of a port that waits"
        );

        open.set(PortOpen::UnderWay);
        faces
            .listen(
                Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                None,
            )
            .expect("the port is listened on again");
        assert!(
            faces.accept_at(1).is_none(),
            "CONTROL: one port the whole time"
        );
        assert_eq!(faces.links.port_due_again(u64::MAX), None);
        assert_eq!(faces.links.port_pace(0), Some(pace), "kept while under way");
        open.set(PortOpen::Listening);
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 1, "the port that listens is asked");
        assert_eq!(faces.links.port_pace(0), None, "let go of once it listens");
    }

    /// Held ports have no connection taken off them, give the read no wait and ask it for no look
    /// again, and are not a port to ask (`ports_to_ask`): a connection waits on its port, and a
    /// read that waits on nothing else does not spin on it. Let go, the port is asked and waited
    /// on as before. Each change of the hold is a move of the ports; holding them again is none.
    /// CONTROL: before the hold, the port, asked at every look, is asked and waited on. Turned red
    /// by a held port that is asked (`accept_at`), waited on or looked at again (`idle_wait`), or
    /// counted to ask, or by a hold that is not let go.
    #[cfg(feature = "listen")]
    #[test]
    fn held_ports_are_neither_asked_nor_waited_on_until_let_go() {
        let asked = Rc::new(Cell::new(0));
        let mut faces: Supervised<Ports> = Supervised::new(
            Ports(asked.clone(), false),
            TestFace {
                life: idle_life(),
                id: 100,
                link: Link::Idle,
            },
            1,
            2,
        )
        .expect("the heap holds two waits");
        faces
            .listen(
                Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                None,
            )
            .expect("the port is bound");
        let port = LinkWait::input(WaitOn::Socket(9));
        // The wait a read makes now, handed back.
        let wait_of = |faces: &mut Supervised<Ports>| {
            let wait = faces.idle_wait(&(), 10_000, &mut || 0u64, [], None);
            let on_port = matches!(wait, IdleWait::Input { ref on, .. } if *on == [port]);
            let none = matches!(wait, IdleWait::None);
            faces.waited(wait);
            (on_port, none)
        };

        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 1, "CONTROL: the port is asked");
        assert!(faces.ports_to_ask(), "CONTROL: a port asked at every look");
        assert_eq!(wait_of(&mut faces), (true, false), "CONTROL: waited on");

        let moves = faces.moves();
        faces.links.hold_ports(true);
        assert_ne!(faces.moves(), moves, "a hold is a move of the ports");
        let moves = faces.moves();
        faces.links.hold_ports(true);
        assert_eq!(faces.moves(), moves, "held again, nothing moves");
        for _ in 0..3 {
            assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        }
        assert_eq!(asked.get(), 1, "a held port is asked for no connection");
        assert!(!faces.ports_to_ask(), "nor counted to ask");
        assert_eq!(
            wait_of(&mut faces),
            (false, true),
            "no wait names it, and no look again is asked for it"
        );

        faces.links.hold_ports(false);
        assert_ne!(faces.moves(), moves, "letting go is a move of the ports");
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 2, "let go, the port is asked");
        assert_eq!(wait_of(&mut faces), (true, false), "and waited on");
    }

    /// A session that listens on no port has none to hold: a hold changes nothing and counts no
    /// move of its links. Turned red by a hold of no port that moves the count, or that is kept.
    #[cfg(feature = "listen")]
    #[test]
    fn a_hold_of_no_port_changes_nothing() {
        let mut faces = supervisor(Link::Idle, 1);
        assert!(!faces.listens(), "CONTROL: no port");
        let moves = faces.moves();
        faces.links.hold_ports(true);
        assert_eq!(faces.moves(), moves, "a hold of no port moves nothing");
        assert!(!faces.links.ports_held, "nor is it kept");
    }
    /// A wake beside the links joins the wait they make, after them; a sleep to the next dial
    /// becomes a wait on the wake for the same time; and where they make no wait, it makes none.
    /// CONTROL: without it the same faces sleep. Turned red by a wake that is left out of a
    /// sleep, which the program's word could then not end, or one that makes a wait of its own.
    #[test]
    fn a_wake_beside_the_links_joins_their_wait_and_makes_none_of_its_own() {
        let wake = LinkWait::input(WaitOn::Wake(5));
        let mut faces = supervisor(Link::Idle, 1);
        set_life(&mut faces, backing_off());
        assert!(
            matches!(
                faces.idle_wait(&(), 10_000, &mut || 1_000u64, [], None),
                IdleWait::Sleep(4_000)
            ),
            "CONTROL: a sleep to the next dial"
        );
        match faces.idle_wait(&(), 10_000, &mut || 1_000u64, [], Some(wake)) {
            IdleWait::Input { on, us, .. } => {
                assert_eq!(on, [wake]);
                assert_eq!(us, 4_000, "the sleep's time");
                // The wait is handed back, as a read does, so the next read has the buffer.
                faces.waited(IdleWait::on(on, us));
            }
            _ => panic!("a sleep beside a wake waits on it"),
        }
        #[cfg(feature = "listen")]
        {
            set_life(&mut faces, standing_by());
            assert!(
                matches!(
                    faces.idle_wait(&(), 10_000, &mut || 0u64, [], Some(wake)),
                    IdleWait::None
                ),
                "the wake made a wait of its own"
            );
        }

        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let link = LinkWait::input(WaitOn::Socket(3));
        let mut faces = supervisor(
            Link::Placed(waited_wire(&local, WaitOn::Socket(3), false)),
            1,
        );
        match faces.idle_wait(&(), 10_000, &mut || 0u64, [], Some(wake)) {
            IdleWait::Input { on, us, .. } => {
                assert_eq!(on, [link, wake], "the wake after the links");
                assert_eq!(us, 10_000);
            }
            _ => panic!("a wait on the link and the wake"),
        }
    }

    /// A wait is gathered in the buffer of the room it is handed, not one of its own, and that
    /// buffer, put back, serves the next wait emptied and with nothing allocated; a wait on no
    /// entry leaves the buffer in the room. CONTROL: the first wait waits on the link. Turned red by
    /// a wait gathered anywhere but the room's buffer, or a put-back that leaves in it what the
    /// last wait waited on.
    #[test]
    fn a_wait_is_gathered_in_the_room_it_is_handed_and_put_back_serves_the_next() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let link = LinkWait::input(WaitOn::Socket(3));
        let mut faces = supervisor(
            Link::Placed(waited_wire(&local, WaitOn::Socket(3), false)),
            1,
        );
        let reserved = faces
            .room
            .waits
            .as_ref()
            .map(Vec::as_ptr)
            .expect("the room holds its buffer");
        let first = faces.idle_wait(&(), 10_000, &mut || 0u64, [], None);
        let IdleWait::Input {
            ref on, us: 10_000, ..
        } = first
        else {
            panic!("CONTROL: the first wait waits on the link");
        };
        assert_eq!(*on, [link], "CONTROL: the first wait waits on the link");
        assert!(
            core::ptr::eq(on.as_ptr(), reserved),
            "the wait is gathered in the room's buffer"
        );
        assert!(!faces.room.holds_buffer(), "the wait holds the buffer");
        faces.waited(first);
        assert!(
            faces.room.waits.as_ref().is_some_and(Vec::is_empty),
            "the buffer comes back emptied"
        );
        let (second, made) = crate::table_tests::allocations(|| {
            faces.idle_wait(&(), 10_000, &mut || 0u64, [], None)
        });
        assert!(
            matches!(second, IdleWait::Input { ref on, us: 10_000, .. } if *on == [link] && core::ptr::eq(on.as_ptr(), reserved)),
            "the buffer put back serves the next wait"
        );
        assert_eq!(made, 0, "the buffer put back is the one reserved");
        faces.waited(second);
        let mut idle = supervisor(Link::Idle, 1);
        assert!(
            matches!(
                idle.idle_wait(&(), 0, &mut || 0u64, [], None),
                IdleWait::None
            ),
            "CONTROL: nothing to look at makes no wait"
        );
        assert!(
            idle.room.holds_buffer(),
            "a wait on no entry leaves the buffer in the room"
        );
    }

    /// A read bounded at nothing waits on its links all the same, for no time, so what the look
    /// finds ready is told to them as any wait's is; with nothing to look at it makes no wait.
    /// CONTROL: a bound above nothing waits on the same link for that long. Turned red by a wait
    /// bounded at nothing that is none (the last arm of `idle_wait`'s match on its waits answering
    /// `None`): a link a read passed over is then read again only once the links move.
    #[test]
    fn a_read_bounded_at_nothing_looks_at_its_links_for_no_time() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let link = LinkWait::input(WaitOn::Socket(3));
        let mut faces = supervisor(
            Link::Placed(waited_wire(&local, WaitOn::Socket(3), false)),
            1,
        );
        let bounded = faces.idle_wait(&(), 10_000, &mut || 0u64, [], None);
        assert!(
            matches!(bounded, IdleWait::Input { ref on, us: 10_000, .. } if *on == [link]),
            "CONTROL: a bound above nothing waits on the link for that long"
        );
        faces.waited(bounded);
        let look = faces.idle_wait(&(), 0, &mut || 0u64, [], None);
        assert!(
            matches!(look, IdleWait::Input { ref on, us: 0, .. } if *on == [link]),
            "a read bounded at nothing looks at the link for no time"
        );
        faces.waited(look);

        let mut idle = supervisor(Link::Idle, 1);
        assert!(
            matches!(
                idle.idle_wait(&(), 0, &mut || 0u64, [], None),
                IdleWait::None
            ),
            "nothing to look at makes no wait"
        );
    }

    #[test]
    fn ending_lets_dials_go_first_then_tells_established_peers_and_keeps_the_dial_role() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let mut faces = supervisor(Link::Idle, 3);
        faces.put_dial(0, dialing(None));
        faces.end_dials_and_ports();
        assert!(
            matches!(dial(&faces).link, Link::Idle),
            "a dial under way is let go of"
        );
        assert!(faces.face_dial(0).is_none(), "with its row");
        let up = session(true, None);
        let up_ended = up.ended.clone();
        let opening = session(false, None);
        let opening_ended = opening.ended.clone();
        faces.put_link(0, Link::Placed(wire(&local, up, false, false)));
        let other = TestFace {
            life: idle_life(),
            id: 1,
            link: Link::Placed(wire(&local, opening, false, false)),
        };
        assert!(faces.place_face(1, other).is_ok());
        let mut shown = 0;
        faces.end_faces(&mut (), true, |_| shown += 1);
        assert_eq!(shown, 2);
        assert_eq!(up_ended.get(), 1, "an established peer is told");
        assert_eq!(opening_ended.get(), 0, "a handshake under way is not");
        assert_eq!(faces.held(), 1);
        assert!(faces.face(1).is_none(), "the others go");
        assert_eq!(faces.places(), 3, "their places stay, free");
        assert!(matches!(dial(&faces).link, Link::Idle));

        faces.put_dial(0, dialing(None));
        faces.end_faces(&mut (), true, |_| {});
        assert!(
            faces.face_dial(0).is_none(),
            "the dial role's dial goes as its face is ended"
        );
        assert!(matches!(dial(&faces).link, Link::Idle));
    }

    /// A test face numbered `id`, holding no link, its life the dial role's not opened yet.
    fn face_numbered(id: FaceId) -> TestFace {
        TestFace {
            id,
            link: Link::Idle,
            life: idle_life(),
        }
    }

    /// A face is built where its place lies, at a place the session holds and no face does: the
    /// face a maker writes in its place is the one the place holds, and a place freed of its face
    /// takes the next. The dial role's place is never vacant nor freed, and a place past the table
    /// lends nothing.
    ///
    /// # Control
    ///
    /// A `vacant` that lent a held place, the dial role's or one past the table reds the `None`s; a
    /// `free` that freed the dial role's reds its `false`; a `fill` that moved the face in reds the
    /// address comparison.
    #[test]
    fn a_face_is_built_where_its_place_lies_and_freed_there() {
        let mut table: TestTable<TestFace, Answer> = table(face_numbered(100), 3);
        let mut handed: *const TestFace = core::ptr::null();
        let made = FacePlaces::vacant(&mut table, 1).and_then(|place| {
            place.fill(|slot| {
                let face = slot.write(face_numbered(1));
                handed = face;
                face
            })
        });
        assert_eq!(made.map(|face| face as *const TestFace), Some(handed));
        assert!(FacePlaces::vacant(&mut table, 1).is_none(), "a held place");
        assert!(
            FacePlaces::vacant(&mut table, 0).is_none(),
            "the dial role's"
        );
        assert!(
            FacePlaces::vacant(&mut table, 3).is_none(),
            "past the table"
        );
        assert!(!FacePlaces::free(&mut table, 0), "the dial role's stays");
        assert!(FacePlaces::free(&mut table, 1));
        assert!(
            FacePlaces::face(&table, 1).is_none(),
            "the place is free of a face"
        );
        assert!(
            FacePlaces::vacant(&mut table, 1).is_some(),
            "and takes the next"
        );
        assert_eq!(FacePlaces::face(&table, 0).map(|face| face.id), Some(100));
    }

    /// A group's place is read as a group's by its kind, holds no face record and lends no place to
    /// put a face in, while a free place of a taken face beside it does.
    ///
    /// # Control
    ///
    /// The taken face's free place beside it is lent. A `vacant` that read no kind reds the
    /// group's `None`; a `kind` read off anything but the table's column reds the group's kind.
    #[test]
    fn a_groups_place_is_read_as_a_group_and_lent_to_no_face() {
        let mut table: TestTable<TestFace, Answer> = table(face_numbered(10), 3);
        assert!(table.let_go(2), "the taken place goes");
        // SAFETY: the maker writes the place whole: its row, its told mark and a free record.
        let made = unsafe {
            table.take(2, face_table::FaceKind::Group, |place, _| {
                let place = place.as_mut_ptr();
                core::ptr::addr_of_mut!((*place).row).write(());
                core::ptr::addr_of_mut!((*place).told).write(());
                core::ptr::addr_of_mut!((*place).up).write(FaceUp::default());
                core::ptr::addr_of_mut!((*place).record).write(TablePlace::free());
            })
        };
        assert!(made.is_some(), "the group takes the place");
        assert_eq!(
            FacePlaces::kind(&table, 2),
            Some(face_table::FaceKind::Group)
        );
        assert!(
            FacePlaces::face(&table, 2).is_none(),
            "a group's place holds no face record"
        );
        assert!(
            FacePlaces::vacant(&mut table, 2).is_none(),
            "no face is put where a group lies"
        );
        assert_eq!(
            FacePlaces::kind(&table, 1),
            Some(face_table::FaceKind::Taken)
        );
        assert!(
            FacePlaces::vacant(&mut table, 1).is_some(),
            "CONTROL: a taken face's free place is lent"
        );
    }

    /// A face is changed while the faces beside it are read, in the order of their places; a free
    /// place and one past the table split nothing.
    ///
    /// # Control
    ///
    /// A split that read the face it lends, or a free place, reds the ids beside it.
    #[test]
    fn a_split_face_is_changed_while_the_faces_beside_it_are_read() {
        let mut table: TestTable<TestFace, Answer> = table(face_numbered(10), 4);
        for (at, id) in [(1, 11), (3, 13)] {
            let put = FacePlaces::vacant(&mut table, at).map(|place| place.put(face_numbered(id)));
            assert!(put.is_some(), "place {at} is free");
        }
        let (face, beside) = FacePlaces::split_face(&mut table, 1).expect("place 1 holds a face");
        assert_eq!(beside.map(|other| other.id).collect::<Vec<_>>(), [10, 13]);
        face.id = 21;
        assert_eq!(FacePlaces::face(&table, 1).map(|face| face.id), Some(21));
        assert!(
            FacePlaces::split_face(&mut table, 2).is_none(),
            "a free place"
        );
        assert!(
            FacePlaces::split_face(&mut table, 4).is_none(),
            "past the table"
        );
    }

    /// A place's row of the dials holds a dial beside its face, goes with the face as the place is
    /// freed, and is empty for the next face at the place; taking out every face but the dial
    /// role's takes their dials and leaves the dial role's.
    ///
    /// # Control
    ///
    /// The dial role's dial stays through every other place's change; a `TablePlace::clear` that
    /// left the row as it was reds the next face's empty row.
    #[test]
    fn a_places_row_of_the_dials_goes_with_its_face() {
        let mut table: TestTable<TestFace, Answer> = table(face_numbered(10), 3);
        let put = FacePlaces::vacant(&mut table, 1).map(|place| place.put(face_numbered(11)));
        assert!(put.is_some());
        for at in 0..2 {
            let place = FacePlaces::place_mut(&mut table, at).expect("a held place");
            assert!(place.dials.is_none(), "a face is put with no dial");
            *place.dials = Some(dialing(None));
        }
        assert!(
            FacePlaces::place(&table, 2).is_none(),
            "a free place lends no row"
        );
        assert!(FacePlaces::free(&mut table, 1));
        let put = FacePlaces::vacant(&mut table, 1).map(|place| place.put(face_numbered(12)));
        assert!(put.is_some());
        assert!(
            FacePlaces::place(&table, 1).is_some_and(|place| place.dials.is_none()),
            "the next face at the place holds no dial"
        );
        if let Some(place) = FacePlaces::place_mut(&mut table, 1) {
            *place.dials = Some(dialing(None));
        }
        FacePlaces::keep_dial_only(&mut table);
        assert!(FacePlaces::face(&table, 1).is_none(), "the others go");
        assert_eq!(
            FacePlaces::kind(&table, 1),
            None,
            "and their places with them"
        );
        assert!(
            FacePlaces::place(&table, 0).is_some_and(|place| place.dials.is_some()),
            "CONTROL: the dial role's dial stays"
        );
    }

    /// A table of one place takes no face beside the dial role's, so a session over it reads every
    /// place in that role. Turned red by a table of one place that answered it takes faces.
    #[test]
    fn a_table_of_one_place_takes_no_face_beside_the_dial_role() {
        let mut one: TestTable<TestFace, Answer, 1> = table(face_numbered(10), 1);
        const { assert!(!<TestTable<TestFace, Answer, 1> as FacePlaces<TestFace>>::TAKES) };
        const { assert!(<TestTable<TestFace, Answer> as FacePlaces<TestFace>>::TAKES) };
        assert!(
            FacePlaces::vacant(&mut one, 1).is_none(),
            "no place past the first"
        );
        let (face, beside) = FacePlaces::split_face(&mut one, 0).expect("the one place");
        assert_eq!(beside.count(), 0, "no face beside the dial role's");
        face.id = 12;
        assert_eq!(FacePlaces::face(&one, 0).map(|face| face.id), Some(12));
    }

    /// A supervisor written in place is whole: no face taken yet, the next numbered from 1,
    /// nothing moved, no port. Turned red by a field it leaves unwritten.
    #[test]
    fn a_supervisor_written_in_place_is_whole() {
        let mut place = MaybeUninit::<LinkSupervisor<Net, TestFace>>::uninit();
        // SAFETY: the place is this frame's, aligned for a supervisor and reached by nothing else.
        unsafe { LinkSupervisor::init_at(place.as_mut_ptr(), Net) };
        // SAFETY: written whole above, and read in place.
        let links = unsafe { place.assume_init_mut() };
        assert_eq!(links.next_face_id(), 1);
        assert_eq!(links.moves(), 0);
        assert_eq!(links.generation(), 0);
        assert!(!links.listens());
        // SAFETY: whole, and dropped once, here.
        unsafe { place.assume_init_drop() };
    }

    /// A face's record is reached to change what the session keeps of it with no reach of the
    /// faces counted, beside the other faces held; a face taken beside the dial role's goes to the
    /// first place no face holds.
    ///
    /// # Control
    ///
    /// A `record_mut` or a `split_record` that counted a move reds the count of moves; a
    /// `free_place` that answered a held place, or the dial role's, reds the places.
    #[test]
    fn a_record_is_reached_beside_the_others_with_no_move_counted() {
        let face = |id| TestFace {
            id,
            link: Link::Idle,
            life: idle_life(),
        };
        let mut faces = supervisor(Link::Idle, 3);
        assert_eq!(faces.free_place(), Some(1));
        assert!(faces.place_face(1, face(1)).is_ok());
        assert_eq!(faces.free_place(), Some(2));
        let moves = faces.moves();
        let (record, beside) = faces.split_record(1).expect("place 1 holds a face");
        assert_eq!(beside.map(|other| other.id).collect::<Vec<_>>(), [100]);
        record.id = 7;
        assert!(faces.record_mut(0).is_some());
        assert_eq!(
            faces
                .records_mut()
                .map(|(at, record)| (at, record.id))
                .collect::<Vec<_>>(),
            [(0, 100), (1, 7)]
        );
        assert_eq!(faces.moves(), moves, "no reach of a face was counted");
        assert!(faces.place_face(2, face(2)).is_ok());
        assert_eq!(faces.free_place(), None, "every place is held");
        assert_eq!(faces.drop_face(&(), 1), Some(7));
        assert_eq!(faces.free_place(), Some(1));
    }

    /// A face's link is as large whatever its stack's dial: a dial under way lies in its place's
    /// row of the dials, and the link only says so. Turned red by a `Link::Dialing` that holds
    /// the dial.
    #[test]
    fn a_link_is_as_large_whatever_its_dial() {
        assert_eq!(
            core::mem::size_of::<Link<u64, [u8; 512]>>(),
            core::mem::size_of::<Link<u64, ()>>()
        );
    }

    /// A link ends its dialing only where it is a dial: a dial's link turns to no link, and a
    /// wire and no link are left as they are. Turned red by an `end_dialing` that idles every
    /// link, or that reads no link as a dial.
    #[test]
    fn only_a_dials_link_ends_its_dialing() {
        let mut link: Link<u8, ()> = Link::Dialing(DialRow(core::marker::PhantomData));
        assert!(link.end_dialing(), "a dial's link");
        assert!(matches!(link, Link::Idle));
        assert!(!link.end_dialing(), "no link is no dial");
        assert!(matches!(link, Link::Idle));
        let mut placed: Link<u8, ()> = Link::Placed(7);
        assert!(!placed.end_dialing(), "a placed link is no dial");
        assert!(matches!(placed, Link::Placed(7)), "and is left as it is");
    }

    /// A face's place and its facts under two threads, every schedule of them run by the model checker.
    #[cfg(all(feature = "model", any(unix, windows)))]
    mod searches {
        use super::*;
        use wz_host_sync::model::{check, scope};
        use wz_host_sync::Parker;

        /// Two threads: a send holds a face's place on one while the other, as a holder of the
        /// session's lock would, lets the link go and finds a placing's try refused, waiting for
        /// neither; the next placing then waits for the send, takes the place once it let go and puts
        /// the next parts in, which the next send writes on, the last parts written only while the
        /// send held them. Turned red by a let go that waits for the send or that the send's let go
        /// does not make (`FaceSite::empty_or_next`), a placing's try that takes a held place, or a
        /// send after the let go that reaches the last parts.
        #[test]
        fn a_link_let_go_while_a_send_holds_it_is_never_written_after_and_the_next_one_is() {
            check(|| {
                let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
                let (first, second) = (Ended::default(), Ended::default());
                let site = FaceSite::<crate::sync::Shared, ApartParts>::empty();
                assert!(site.hold(sent_parts(&aborted, &ended, &first)).is_none());
                let next = sent_parts(&aborted, &ended, &second);
                let (taken, done) = (Parker::new(), Parker::new());
                scope(|threads| {
                    threads.spawn(|| {
                        // SAFETY: the test keeps no handle of the parts past the send.
                        let mut send = unsafe { site.hold_send() }.expect("the place holds parts");
                        taken.unpark();
                        done.park();
                        if let Some(tx) = send.tx() {
                            tx.fetch_add(1, Ordering::SeqCst);
                        }
                    });
                    taken.park();
                    site.empty_or_next();
                    assert!(
                        site.try_hold_for_placing().is_none(),
                        "a placing's try finds the place held and waits for nothing"
                    );
                    done.unpark();
                    site.hold_for_placing().fill(move || next);
                });
                assert_eq!(
                    first.load(Ordering::SeqCst),
                    1,
                    "the last parts written by the send that held them"
                );
                // SAFETY: as above.
                let mut send = unsafe { site.hold_send() }.expect("the parts placed");
                send.tx()
                    .expect("the placed parts' send part")
                    .fetch_add(1, Ordering::SeqCst);
                drop(send);
                assert_eq!(
                    second.load(Ordering::SeqCst),
                    1,
                    "the next send writes on the parts placed"
                );
                assert_eq!(first.load(Ordering::SeqCst), 1, "and never on the last");
            });
        }

        /// A sender whose try found the place held and asked is told once, as the holder lets go, and
        /// not while the place is held; an ask on a free place is told at once; a let go no sender
        /// asked of, a try that found the place held, and a place whose watch is let go of tell
        /// nothing. Turned red by a let go that tells no ask (`FaceSite::let_go`), an ask told twice or
        /// kept for a later let go (`RoomWatch::tell`), a try that found the place held telling the
        /// ask (`FaceSite::try_lend`), or an ask on a free place left untold (`FaceSite::ask_room`).
        #[test]
        fn a_sender_that_found_the_place_held_is_told_as_its_holder_lets_go() {
            check(|| {
                let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
                let site = FaceSite::<crate::sync::Shared, ApartParts>::empty();
                assert!(site.hold(held_parts(&aborted, &ended)).is_none());
                let told = alloc::sync::Arc::new(WakeTally::default());
                site.watch_room(Some(Waker::from(alloc::sync::Arc::clone(&told))));
                // The place held by a lend on a thread of its own while `inside` runs here.
                let held_while = |inside: &dyn Fn()| {
                    let (taken, done) = (Parker::new(), Parker::new());
                    scope(|threads| {
                        threads.spawn(|| {
                            let lent = site.lend(|_| {
                                taken.unpark();
                                done.park();
                            });
                            assert_eq!(lent, Some(()), "the place holds parts");
                        });
                        taken.park();
                        inside();
                        done.unpark();
                    });
                };
                held_while(&|| {
                    assert!(
                        matches!(site.try_lend(|_| ()), Lend::Held),
                        "CONTROL: a try finds the place held"
                    );
                    site.ask_room();
                    assert_eq!(
                        told.0.load(Ordering::SeqCst),
                        0,
                        "nothing told while it is held"
                    );
                });
                assert_eq!(
                    told.0.load(Ordering::SeqCst),
                    1,
                    "told once as the holder let go"
                );
                held_while(&|| {
                    assert!(matches!(site.try_lend(|_| ()), Lend::Held));
                });
                assert_eq!(
                    told.0.load(Ordering::SeqCst),
                    1,
                    "a try that asked nothing is told nothing"
                );
                site.ask_room();
                assert_eq!(
                    told.0.load(Ordering::SeqCst),
                    2,
                    "an ask on a free place told at once"
                );
                assert_eq!(site.lend(|_| ()), Some(()));
                assert_eq!(told.0.load(Ordering::SeqCst), 2, "and spent");
                site.watch_room(None);
                held_while(&|| site.ask_room());
                assert_eq!(
                    told.0.load(Ordering::SeqCst),
                    2,
                    "a watch let go of tells no one"
                );
            });
        }

        /// A close left while another thread lets go of the face's place is told once, whichever of
        /// the two finds it, and none is left to make. Turned red by a holder that does not look
        /// for a change after it lets go (`FaceSite::after_let_go`), or by either's fence left
        /// out, the holder's before its look or the leaver's before its try, after which each may
        /// miss what the other wrote.
        #[test]
        fn a_close_left_as_the_place_is_let_go_of_is_told_once() {
            check(|| {
                let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
                let site = FaceSite::<crate::sync::Shared, ApartParts>::empty();
                assert!(site.hold(held_parts(&aborted, &ended)).is_none());
                scope(|threads| {
                    threads.spawn(|| assert_eq!(site.lend(|_| ()), Some(())));
                    site.close_or_next();
                });
                assert_eq!(ended.load(Ordering::SeqCst), 1, "told by one of the two");
                assert!(!site.holds_next(), "and nothing left to make");
            });
        }

        /// A sender that finds the place held and asks is told once, however its ask meets the
        /// let go. Turned red by an ask the holder's let go misses and the asker does not look
        /// again for (`FaceSite::ask_room`), or one told by both.
        #[test]
        fn an_ask_that_meets_the_let_go_is_told_once() {
            check(|| {
                let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
                let site = FaceSite::<crate::sync::Shared, ApartParts>::empty();
                assert!(site.hold(held_parts(&aborted, &ended)).is_none());
                let told = alloc::sync::Arc::new(WakeTally::default());
                site.watch_room(Some(Waker::from(alloc::sync::Arc::clone(&told))));
                let asked = scope(|threads| {
                    threads.spawn(|| assert_eq!(site.lend(|_| ()), Some(())));
                    let held = matches!(site.try_lend(|_| ()), Lend::Held);
                    if held {
                        site.ask_room();
                    }
                    held
                });
                assert_eq!(told.0.load(Ordering::SeqCst), u32::from(asked));
            });
        }

        /// Two threads writing one link, both leaving writes owed and one draining after, as a
        /// send under the place and the read's step outside it do, lose no count, and end owing a
        /// write exactly when the last drain began before the last write left owed. Turned red by a
        /// count of the writes moved by a load and a store (a lost write), or a drain that stores
        /// what it reads as it ends.
        #[test]
        fn two_writers_of_a_link_end_with_its_last_owed_write_kept() {
            check(|| {
                const WRITES: u32 = 3;
                let facts = SiteFacts::new();
                let last_drain = scope(|threads| {
                    let drains = threads.spawn(|| {
                        let mut last = None;
                        facts.wrote(facts.write_mark(), true);
                        for _ in 0..2 {
                            let mark = facts.write_mark();
                            facts.wrote(mark, false);
                            last = Some(mark);
                        }
                        last
                    });
                    for _ in 1..WRITES {
                        facts.wrote(facts.write_mark(), true);
                    }
                    drains.join()
                });
                assert_eq!(
                    facts.written.load(Ordering::SeqCst),
                    WRITES,
                    "no write left owed is lost"
                );
                assert_eq!(
                    facts.owes_write(),
                    last_drain != Some(WriteMark(WRITES)),
                    "owed exactly while the last drain began before the last write"
                );
            });
        }

        /// A read of a link's facts takes nothing of the face's place, so a send that tries the place
        /// while another thread reads the link over and over never finds it held: a droppable send is
        /// dropped behind a send alone. Turned red by a fact read through a lend of the place, whose
        /// lends the tries then meet.
        #[test]
        fn a_read_of_a_links_facts_never_holds_its_place_against_a_send() {
            check(|| {
                let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
                let site = FaceSite::<crate::sync::Shared, ApartParts>::empty();
                assert!(site.hold(held_parts(&aborted, &ended)).is_none());
                site.facts().tell(ReadFacts {
                    established: true,
                    ..ReadFacts::default()
                });
                scope(|threads| {
                    threads.spawn(|| {
                        let row = OnSite::new(&site, Rc::new(HeldEnd::default()));
                        // SAFETY: the row outlives every read of the link.
                        let placed = unsafe { PlacedLink::new(&row, None, None) };
                        let at = placed.wire();
                        let _ = (at.look(), at.established(), at.node(), at.close_reason());
                    });
                    for _ in 0..2 {
                        assert_eq!(
                            site.try_lend(|_| ()),
                            Lend::Lent(()),
                            "no try of the place meets a read of its link"
                        );
                    }
                });
            });
        }

        /// A link whose place another thread holds reads the facts its read told at once, waiting for
        /// nothing, as it does once that thread lets go of the place. Turned red by a read that waits
        /// for the place (the test then never ends), or one that reads a held place as quiet.
        #[test]
        fn a_link_another_thread_holds_reads_its_told_facts_and_waits_for_nothing() {
            check(|| {
                let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
                let site = FaceSite::<crate::sync::Shared, ApartParts>::empty();
                assert!(site.hold(held_parts(&aborted, &ended)).is_none());
                site.facts().tell(ReadFacts {
                    established: true,
                    holds_input: true,
                    ..ReadFacts::default()
                });
                let row = OnSite::new(&site, Rc::new(HeldEnd::default()));
                // SAFETY: the row outlives every read of the link.
                let placed = unsafe { PlacedLink::new(&row, None, None) };
                let at = placed.wire();
                assert!(at.holds_input(), "CONTROL: a place no thread holds");
                let (taken, done) = (Parker::new(), Parker::new());
                scope(|threads| {
                    threads.spawn(|| {
                        site.lend(|_| {
                            taken.unpark();
                            done.park();
                        });
                    });
                    taken.park();
                    let read = (at.holds_input(), at.established());
                    done.unpark();
                    assert_eq!(
                        read,
                        (true, true),
                        "a place another thread holds reads the facts told"
                    );
                });
                assert!(at.holds_input(), "and once the place is let go of");
            });
        }

        /// The faces ended while a read holds a face's place: the face's link is aborted at once and
        /// its close owed, told exactly once as the read lets go of the place, and not again at a
        /// later lend. Turned red by a close not made (`FaceSite::carry_next`), made twice, or one told
        /// through a wait on the held place (the test then never ends).
        #[test]
        fn a_close_owed_while_a_read_holds_the_face_is_told_once_as_it_lets_go() {
            check(|| {
                let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
                let end = Rc::new(HeldEnd::default());
                let row = site_face_row(Some(held_parts(&aborted, &ended)), &end);
                let site = row.site;
                let dial = SiteFace {
                    id: 100,
                    link: placed_from(row),
                    life: idle_life(),
                };
                let mut faces: Supervised<Net, SiteFace> =
                    Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
                let (taken, done) = (Parker::new(), Parker::new());
                scope(|threads| {
                    threads.spawn(|| {
                        site.lend(|_| {
                            taken.unpark();
                            done.park();
                        });
                    });
                    taken.park();
                    faces.end_faces(&mut (), true, |_| {});
                    assert!(end.aborted.get(), "the link aborted at once, with no lend");
                    assert_eq!(
                        ended.load(Ordering::SeqCst),
                        0,
                        "no close told while the read holds the face"
                    );
                    done.unpark();
                });
                assert_eq!(
                    ended.load(Ordering::SeqCst),
                    1,
                    "the close told once, as the read let go"
                );
                assert!(site.lend(|_| ()).is_some());
                assert_eq!(
                    ended.load(Ordering::SeqCst),
                    1,
                    "and not again at a later lend"
                );
            });
        }
    }
}
