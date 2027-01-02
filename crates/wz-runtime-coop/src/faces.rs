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
use core::mem::ManuallyDrop;
use core::ptr::addr_of_mut;

use wz_session_core::bounded::Static;
use wz_session_core::bounded::{push_text, BoundedVec, Lent, SeqsGrow, Storage, ZeroOption};
#[cfg(feature = "listen")]
use wz_session_core::bounded::{Arena, At, Laid};
use wz_session_core::caps;
#[cfg(any(test, wz_closes_by_turns))]
use wz_session_core::close_confirm::CloseAsks;
use wz_session_core::close_confirm::{CloseAnswer, CloseQuestion};
use wz_session_core::close_reason::CloseReason;
#[cfg(feature = "link-capacity")]
use wz_session_core::diag::Doublings;
use wz_session_core::face_table::{self, FaceTable};
#[cfg(wz_link_owes)]
use wz_session_core::link::LostCause;
#[cfg(feature = "link-takeover")]
use wz_session_core::link_admission::{held_link, TakesOver};
#[cfg(feature = "listen")]
use wz_session_core::link_admission::{judge_second_link_by, SecondLink};
#[cfg(feature = "listen")]
use wz_session_core::link_life::LinkRead;
use wz_session_core::link_life::{LinkInput, LinkPhase, LinkRole};
use wz_session_core::locator_directory::LocatorText;
use wz_session_core::peer_row::{PeerLocked, PeerParts, PeerRow};
#[cfg(feature = "listen")]
use wz_session_core::policy::{CrossingLinks, LinkTieOrder};
#[cfg(feature = "listen")]
use wz_session_core::policy_binding::{Bound, PolicyValue};
#[cfg(feature = "resource-snapshot")]
use wz_session_core::resource_snapshot::{BuildMessageReading, BuildReceiveLedger};
use wz_session_core::rising_count::RisingCount;
use wz_session_core::session_zid::{SessionZid, ZID_MAX};
use wz_session_core::zid_hex::same_zid;

use crate::atomic::{fence, AtomicU32, Ordering};
use crate::dial::{Begun, DialOver};
use crate::link_cells::{CountKind, FaceParts, OneTask};
use crate::session_drive::{
    hears_within_us, CloseClock, CloseTurn, LinkBody, LinkReadiness, LinkWait, LinkWaits, MadeHold,
    OpenedLink, PendingDial, RestClock, SessionDatagramLink, SessionLinks, SharedPump, WaitOn,
    CLOSE_OVER_US, LOOK_US,
};
#[cfg(wz_link_owes)]
use crate::session_drive::{InputStore, ReadBy};
#[cfg(feature = "listen")]
use crate::session_drive::{LinkListener, Locator, PortOpen};
use crate::stream_link::DialPeer;
#[cfg(feature = "listen")]
use crate::stream_link::Taken;
use crate::sync::{Lend, LockKind, PlaceHold, PlaceLock, RankHeld};
#[cfg(feature = "listen-in-background")]
use wz_session_core::link_life::RetryPace;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::transport_refusal::{EndpointAt, HandshakeLoss, Refusal};

#[cfg(feature = "listen")]
mod ports;
mod wait;

#[cfg(feature = "listen")]
use ports::Ports;
#[cfg(feature = "listen")]
pub use wait::PortsFound;
#[cfg(any(feature = "listen", feature = "group"))]
pub use wait::{gather_faces, EntryRead, FacesNamed, FacesPut, QuietKept};
pub use wait::{
    put_face_entries, wait_bound, wait_rows, FaceEntry, LentRows, NoRowsLent, RowsLent, WaitRows,
    WaitedFaces,
};

/// The number a session knows one of its faces by.
pub type FaceId = u64;

/// How long a read waits, at most, before it asks a dial under way again, in milliseconds: the
/// stack gives no wait for a connection being made, so the dial is looked at on this tick. The answer
/// of a dial that names it ([`PendingDial::answer_wait`]) is read as it comes.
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

    /// How a second link to the link's node, gone the other way, is judged against it where its
    /// endpoint states it apart from the session's `crossing-links`
    /// (`SessionLinkActions::stated_crossing`); `None` for the session's
    /// (`LinkSupervisor::read_node`). The provided form states none.
    #[cfg(all(feature = "listen", feature = "link-settings"))]
    fn crossing(&self) -> Option<CrossingLinks> {
        None
    }

    /// The link ends: an established peer is told so, behind everything the link holds, which
    /// it writes as far as its stream takes it within its close's wait before its stream ends. A
    /// session that holds other links waits for nothing else of the peer
    /// (`SessionLinkActions::end_link_beside_others`): the caller may be the thread that reads
    /// them, and the end of the session drained the link before
    /// ([`FacePlaces::closes_side_by_side`]). In a session of one link this is the close whole,
    /// its wait for the peer's end included (`SessionLinkActions::end_link`). A link told already
    /// ([`Self::tell_end`]) is told nothing again.
    fn end(&self);

    /// Whether the link was told its end ([`Self::tell_end`]) by the owner that keeps it: nothing
    /// more is sent on it, and it is read only for what its peer sent before the peer read so. The
    /// one answer to whether a link that has not ended is one to send on, now or once its
    /// handshake completes: such a link is none the session's sends go through
    /// ([`takes_sends`]), and none that holds its node (`LinkSupervisor::link_to_node`). The
    /// provided form says it was not.
    fn told_end(&self) -> bool {
        false
    }

    /// What the link's session asked its peer ahead of its Close as it told the link its end
    /// ([`Self::tell_end`], `SessionLinkActions::end_question`), asked for by a turn of its close that
    /// the link answered [`CloseTurn::Asks`]: it writes it where the link kept it
    /// (`SessionDatagramLink::asking_turn`). The provided form asked nothing.
    fn end_question(&self) -> Option<CloseQuestion> {
        None
    }

    /// What the peer answers it by, asked for as [`Self::end_question`] by a turn that reads the peer
    /// (`SessionLinkActions::answer_awaited`). The provided form asked nothing.
    fn answer_awaited(&self) -> Option<CloseAnswer> {
        None
    }

    /// Tell an established peer the link ends, and leave its drain to whoever ends it: its Close
    /// goes behind everything the link holds, and no data frame opens on the link after it
    /// (`SessionLinkActions::tell_link_end`). The link writes them in its close's turns
    /// ([`FaceWire::close_turn`]), and waits for nothing here. A link told already is told
    /// nothing again, so each turn of its close may tell it.
    fn tell_end(&self);

    /// Whether what the calling thread sends on the link waits for the step of the program that
    /// drives the session (`SessionLinkActions::left_to_step`), so a close it made would let go of
    /// what the link holds. The provided form is a link any thread writes.
    #[cfg(feature = "app-link")]
    fn left_to_step(&self) -> bool {
        false
    }

    /// Write what other threads left the program's step, on the thread that makes it
    /// (`SessionLinkActions::step_writes`).
    #[cfg(feature = "app-link")]
    fn step_writes(&self) {}

    /// The reason this end staged for the link's Close, once it staged one
    /// (`SessionLinkActions::close_reason`): a Close its peer sent stages none.
    fn close_reason(&self) -> Option<CloseReason>;

    /// Whether the link's session ended on a Close its peer sent
    /// (`SessionLinkActions::handshake_loss`), which the life of a face that dials again reads
    /// for the session's `peer-close-is-final` ([`FaceNews::closed_by_peer`]). The provided
    /// form says not, as [`Self::end_cause`] tells nothing.
    fn closed_by_peer(&self) -> bool {
        false
    }

    /// Whether the link's session ended its handshake on an answer it refused
    /// (`HandshakeLoss::is_refusal`), which no second dial of the node would answer otherwise, where
    /// the reason of its Close need not say so. The provided form says not, as
    /// [`Self::closed_by_peer`] does.
    fn refused_answer(&self) -> bool {
        false
    }

    /// Whether the answer the link's session refused was none to its dial
    /// (`HandshakeLoss::answers_anew`), so a second dial of the node would be answered otherwise.
    /// The provided form says not, as [`Self::closed_by_peer`] does.
    fn answers_anew(&self) -> bool {
        false
    }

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
    /// stack, which may have been what stood in their way (`FaceWire::write_owed_now`). The
    /// provided form keeps nothing: a session whose sends never wait on a frame of its link.
    fn offer_kept(&self) {}

    /// Whether a send place of the link keeps the chain of a sender that waits for its room itself,
    /// behind which every other message is refused whatever room the link has: asked under the
    /// face's place ([`FaceSite::stands_behind_chain`]). The provided form keeps none.
    fn keeps_waiting_chain(&self) -> bool {
        false
    }

    /// The link begins to owe its stack the rest of a write, told by a holder of the face's place as
    /// the write is counted owed ([`FaceSite::tell_written`]): what has the link's next step made at
    /// once in a session read by the dues of its links alone. The provided form has none.
    fn begins_to_owe(&self) {}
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

    /// Count one message sent for the link that the session dropped before it asked the link
    /// ([`LinkLoss::messages_this_life`]).
    #[cfg(feature = "link-loss-count")]
    fn count_lost(&self);

    /// The messages the link answered as sent that never left it, since this was last asked.
    #[cfg(feature = "link-loss-count")]
    fn take_never_left(&self) -> wz_session_core::link::NeverLeft;

    /// `lifetime-counts` — the link's transport counters, in a build whose links keep them
    /// (`transport-stats` of `wz-session-core`). Required, so no link is left out of the session's
    /// totals by a provided zero.
    #[cfg(wz_link_stats)]
    fn stats(&self) -> wz_session_core::stats::TransportStatsReport;

    /// `lifetime-counts` — what the link counted so far, its loss and its counters read at once.
    #[cfg(feature = "lifetime-counts")]
    fn totals(&self) -> LinkTotals {
        let lost = LinkTotals::lost(self.loss());
        #[cfg(wz_link_stats)]
        let lost = LinkTotals {
            stats: self.stats(),
            ..lost
        };
        lost
    }
}

/// What a link counted over its life, kept past it (`lifetime-counts`): what the session handed
/// it that it did not carry, and its transport counters where the build keeps them. Summed over a session's links, those up
/// and those let go of, it is what the session counted since its open, which no link's life ends.
#[cfg(feature = "lifetime-counts")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkTotals {
    /// The frames the links did not write.
    pub lost_frames: u64,
    /// The network messages sent for a link that the session did not put on the wire, each
    /// life's count added as it ends.
    pub lost_messages: u64,
    /// The transport counters (`commons/zenoh-stats/src/stats.rs` @ `fn init_stats`).
    #[cfg(wz_link_stats)]
    pub stats: wz_session_core::stats::TransportStatsReport,
}

#[cfg(feature = "lifetime-counts")]
impl LinkTotals {
    /// What one link lost, with no transport counter read.
    pub fn lost(loss: LinkLoss) -> Self {
        Self {
            lost_frames: loss.frames,
            lost_messages: loss.messages_this_life,
            #[cfg(wz_link_stats)]
            stats: wz_session_core::stats::TransportStatsReport::default(),
        }
    }

    /// Add what `other` counted to these counts, each saturating.
    pub fn absorb(&mut self, other: &Self) {
        self.lost_frames = self.lost_frames.saturating_add(other.lost_frames);
        self.lost_messages = self.lost_messages.saturating_add(other.lost_messages);
        #[cfg(wz_link_stats)]
        self.stats.absorb(&other.stats);
    }
}

/// What a session handed one link and the link did not carry (`link-loss-count`), the counts read
/// at once.
#[cfg(feature = "link-loss-count")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkLoss {
    /// The frames the link did not write, counted over its transmit half's whole life, which a
    /// reconnect on the same half does not end.
    pub frames: u64,
    /// The network messages sent for the link that the session did not put on the wire in the
    /// link's current life, for any cause on the session's side, a message sent in fragments
    /// counted once.
    pub messages_this_life: u64,
    /// Of the data messages among them, those lost after a frame had taken them
    /// (`wz_session_core::transport_tx::LinkTx::framed_data_lost_this_life`), a message whose chain
    /// of fragments was cut with some of it gone counted here too (`link-loss-detail`).
    #[cfg(feature = "link-loss-detail")]
    pub framed_data_this_life: u64,
}

#[cfg(feature = "link-loss-count")]
impl LinkLoss {
    /// Add what `other` lost to these counts, each saturating.
    pub fn absorb(&mut self, other: &Self) {
        self.frames = self.frames.saturating_add(other.frames);
        self.messages_this_life = self
            .messages_this_life
            .saturating_add(other.messages_this_life);
        #[cfg(feature = "link-loss-detail")]
        {
            self.framed_data_this_life = self
                .framed_data_this_life
                .saturating_add(other.framed_data_this_life);
        }
    }
}

/// What the session's record of a face keeps of what the link placed at the face counts
/// ([`PeerParts::Placed`]), read with nothing of the link's place held: the reading the session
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

    /// Count one message sent for the link that the session dropped before it asked the link:
    /// whether the record keeps such a count, provided as that it does not.
    #[cfg(feature = "link-loss-count")]
    fn count_lost(&self) -> bool {
        false
    }

    /// The messages the link answered as sent that never left it, since this was last asked: provided
    /// as none, for a record that keeps no such count.
    #[cfg(feature = "link-loss-count")]
    fn take_never_left(&self) -> wz_session_core::link::NeverLeft {
        wz_session_core::link::NeverLeft::default()
    }

    /// `lifetime-counts` — what the link counted so far ([`LinkTotals`]),
    /// `None` where it could not be read: provided as that, for a record that keeps no count.
    #[cfg(feature = "lifetime-counts")]
    fn link_totals(&self) -> Option<LinkTotals> {
        None
    }
}

/// `lifetime-counts` — what the link placed at a face, as `link` holds it, has counted so far,
/// while it holds one that keeps a count.
#[cfg(feature = "lifetime-counts")]
fn totaled<W: LinkCounts, M>(link: &Link<W, M>) -> Option<LinkTotals> {
    link.placed().and_then(LinkCounts::link_totals)
}

/// `link-loss-count` — the messages the link placed at a face, as `link` holds it, has lost in its
/// life, while it holds one that keeps a count.
#[cfg(feature = "link-loss-count")]
fn lost_of<W: LinkCounts, M>(link: &Link<W, M>) -> Option<u64> {
    let loss = link.placed().and_then(LinkCounts::link_loss)?;
    Some(loss.messages_this_life)
}

/// `resource-snapshot` — what the link placed at a face, as `link` holds it, has counted, while
/// it holds one: a link counts from the moment it is put in, its handshake included, until it is
/// let go of.
#[cfg(feature = "resource-snapshot")]
fn counted<W: LinkCounts, M>(link: &Link<W, M>) -> Option<BuildMessageReading> {
    link.placed().map(LinkCounts::message_reading)
}

/// What the supervisor reads of a face's row beside its fields ([`PeerLocked`]): the engine's parts
/// of the row, and what the engine says of a face that the row's fields do not. The supervisor
/// reads and replaces the row's link alone, and reads the link's wire off what the row keeps of it
/// ([`PlacedWire`]).
pub trait PeerLink<N: CountKind = OneTask>:
    PeerParts<
        Placed: LinkCounts + PlacedWire,
        Life = wz_session_core::link_life::FaceLife,
        Up = face_table::FaceUp,
        Replay: Default,
        Facts: Default,
        Ingress: Default,
        Lost: Default,
    > + Sized
{
    /// What the drive loop pumps for the face's link, which a dial under way makes, and how
    /// whatever reads the link shares it ([`SharedPump`]): a dial answers with the two handles
    /// on the link, and the sink's type is the one the pump names.
    type Pump: SharedPump<N>;

    /// What owns a link the face's dial made, as the face is handed it for its handshake: its two
    /// handles where the link lies in a cell of its own ([`OpenedLink`]), or what owns it in a
    /// place of the session's (`MadeHold::Made`).
    type MadeBy;

    /// Hold `made`, the link the face's dial made, in `row` for its handshake. The row's dial keeps
    /// what it names of the endpoint ([`Dial::name`]) until the link is placed.
    /// A face whose link holds it reads as the dial made at its next read while its life still
    /// dials ([`LinkSupervisor::read_face`]).
    fn hold_made(row: &mut PeerLocked<Self>, made: Self::MadeBy);

    /// `link-loss-count` — what the face's link lost in its life ([`LinkLoss`]), handed as the
    /// face lets the link go ([`LinkSupervisor::put_link`], [`LinkSupervisor::put_dial`]): a
    /// face that dials again holds the link of each life in turn, each counting from zero, so what
    /// the face lost over them is what it was handed and what its link holds now. Provided as
    /// keeping nothing, for a row that keeps no such count.
    #[cfg(feature = "link-loss-count")]
    fn life_lost(row: &mut PeerLocked<Self>, loss: LinkLoss) {
        let _ = (row, loss);
    }

    /// Whether the face holds the departure of its lost link untold to the session's watchers of
    /// its faces, as its row's told mark `told` says: the dial role's face dials again only once
    /// it does not, so its one place never holds the next arrival beside that departure. A row
    /// whose faces nothing watches holds none, the provided answer.
    #[cfg(feature = "connectivity")]
    fn owes_departure(told: &Self::Told) -> bool {
        let _ = told;
        false
    }

    /// What a look at the face of `row` reads of the departure of its lost link
    /// ([`wz_session_core::link_life::UnicastLink::read_departure`]): the input that dials the
    /// dial role's face again.
    #[cfg(feature = "connectivity")]
    fn read_departure(row: &PeerLocked<Self>) -> LinkInput {
        row.life.read_departure(|| Self::owes_departure(&row.told))
    }

    /// What the face keeps of its link while it is established: a face whose link the session's
    /// sends go through. A row whose established link the sends do not go through, one that
    /// carries another row's face, answers `None`; the provided answer is every established
    /// link's.
    fn up(row: &PeerLocked<Self>) -> Option<&Self::Placed> {
        takes_sends(row)
    }

    /// The wire of the face's link while it is up ([`Self::up`]).
    fn up_wire(row: &PeerLocked<Self>) -> Option<<Self::Placed as PlacedWire>::Wire<'_>> {
        Self::up(row).map(PlacedWire::wire)
    }
}

/// What the row keeps of its link while the link is established, whether or not the session's
/// sends go through it: what a duty of the link itself, its lease and its keep-alive, is done
/// over.
pub fn established<K: PeerParts<Life = wz_session_core::link_life::FaceLife>>(
    row: &PeerLocked<K>,
) -> Option<&K::Placed> {
    if row.life.phase() == LinkPhase::Up {
        row.link.placed()
    } else {
        None
    }
}

/// Whether the row's link was told its end ([`FaceSession::told_end`]).
pub fn told_end<K: PeerParts>(row: &PeerLocked<K>) -> bool
where
    K::Placed: PlacedWire,
{
    row.link.wire().is_some_and(|wire| wire.told_end())
}

/// What the row keeps of its link while the session's sends go through it: the link established
/// ([`established`]) and not told its end ([`told_end`]).
pub fn takes_sends<K: PeerParts<Life = wz_session_core::link_life::FaceLife>>(
    row: &PeerLocked<K>,
) -> Option<&K::Placed>
where
    K::Placed: PlacedWire,
{
    established(row).filter(|_| !told_end(row))
}

/// The wire of the row's link while it is established ([`established`]).
pub fn established_wire<K: PeerParts<Life = wz_session_core::link_life::FaceLife>>(
    row: &PeerLocked<K>,
) -> Option<<K::Placed as PlacedWire>::Wire<'_>>
where
    K::Placed: PlacedWire,
{
    established(row).map(PlacedWire::wire)
}

/// What a face's row keeps of its placed link ([`PeerParts::Placed`]), read as the link's wire:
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

    /// Whether the link's session has ended or was asked to end ([`LinkEnd::over`]): what the
    /// life of the face that holds it reads as its end ([`LinkSupervisor::read_face`]).
    fn over(&self) -> bool {
        self.finished()
    }

    /// Whether the link holds input its next step reads without a wait
    /// ([`SessionDatagramLink::holds_input`]).
    fn holds_input(&self) -> bool;

    /// Whether the link owes its stack the rest of a frame it was handed.
    #[cfg(wz_link_owes)]
    fn owes_write(&self) -> bool;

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

    /// Whether the link lies on a transport of the program's, whose room comes of the program's own
    /// calls. Its stack may name the wait for its input alone: a datagram link names none for room it
    /// does not wait for.
    fn by_the_program(&self) -> bool {
        let waits = [self.input_wait(), self.room_wait()];
        waits
            .into_iter()
            .flatten()
            .any(|on| matches!(on, WaitOn::AppLink(_)))
    }

    /// How long until the link is to be stepped whatever input comes
    /// ([`SessionDatagramLink::step_due_ms`]): what bounds a wait on its input. The provided form
    /// is a link with no timer of its own.
    #[cfg(wz_link_steps)]
    fn step_due_ms(&self) -> Option<u64> {
        None
    }

    /// Have the link write what it owes its stack, as far as the stack takes it now, and then its
    /// session offer the batches its conduits keep behind it ([`FaceSession::offer_kept`]): the
    /// link's write's answer ([`SessionDatagramLink::write_owed_now`]).
    #[cfg(wz_link_owes)]
    fn write_owed_now(&self) -> Result<(), LostCause>;

    /// What a send the link has no room for waits for while other threads read and send beside it,
    /// once the link wrote what it owes as far as its stack takes it now.
    #[cfg(wz_link_owes)]
    fn room_owed(&self) -> RoomOwed {
        if !self.owes_write() || self.write_owed_now().is_err() {
            return RoomOwed::Unnamed;
        }
        if !self.owes_write() {
            return RoomOwed::Written;
        }
        self.input_wait().map_or(RoomOwed::Unnamed, RoomOwed::On)
    }

    /// Read what the link's stack holds before a wait for its room that nothing reads the link
    /// beside, `by` saying whose wait it is ([`SessionDatagramLink::read_ahead`]), and tell the face's read what the link then holds. The
    /// provided form reads nothing.
    #[cfg(wz_link_owes)]
    fn read_ahead(&self, by: ReadBy<'_>) -> Option<bool> {
        let _ = by;
        Some(false)
    }

    /// What a read's wait reads of the link ([`WireLook`]), in one look: a handle whose every
    /// read takes a hold of the link's place reads the three facts under one hold.
    fn look(&self) -> WireLook {
        if self.holds_input() {
            WireLook::HoldsInput
        } else if self.waits_for_buffer() {
            WireLook::WaitsForBuffer
        } else if self.waits_for_room() {
            WireLook::WaitsForRoom
        } else {
            #[cfg(wz_link_owes)]
            if self.owes_write() {
                return WireLook::OwesWrite;
            }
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

    /// One turn that reads the link's peer out, by the thread that reads the session's links
    /// (`SessionDatagramLink::read_out_turn`): what [`LinkSupervisor::read_out_turn`] gives each. The
    /// provided form reads nothing.
    #[cfg(any(test, wz_closes_by_turns))]
    fn read_out_turn(&self, now_us: u64) -> CloseTurn {
        let _ = now_us;
        CloseTurn::Held
    }
}

/// What a read's wait reads of a link ([`FaceWire::look`]): the first of these that holds, in
/// the order the wait takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireLook {
    /// The link holds input its next step reads: the read waits for nothing.
    HoldsInput,
    /// Its stack holds input it cannot read until another link gives a receive buffer back, or its
    /// reader reads no more of it until another send lets go of the face's place: no wait on the
    /// link ends either.
    WaitsForBuffer,
    /// Its reader left what it writes to the holder of the face's place, who wakes it, and reads
    /// on: waited on for its input alone, never its room, which would end the wait at once on a
    /// link that has some ([`ReadFacts::waits_for_place`]).
    WaitsForPlace,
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

/// How a face's owner tells that the session of a link ended, and ends it ([`SiteRow::end`]): a
/// link whose session its owner steps itself ends as the owner's last step of it said, and is let
/// go of by the owner once no step of it is under way.
pub trait LinkEnd {
    /// Whether the link's session has ended.
    fn finished(&self) -> bool;

    /// End the link's session, whatever it is doing. One a step of its owner is running ends
    /// once that step has returned.
    fn abort(&self);

    /// Whether the link's session has ended or was asked to end ([`Self::abort`]): what a look at
    /// the link's life reads as its end, so that an end asked for while a step of its owner runs
    /// is not read after that step only. An end that cannot tell the two apart reads its end.
    fn over(&self) -> bool {
        self.finished()
    }
}

/// Whether `link` has input in its stack it cannot read until another link gives a receive buffer
/// back (`SessionDatagramLink::waits_for_buffer`): never in a build that only dials, whose links
/// read into buffers of their own.
fn waits_for_buffer<L: ?Sized + SessionDatagramLink>(link: &L) -> bool {
    #[cfg(feature = "session-unicast-accept")]
    {
        link.waits_for_buffer()
    }
    #[cfg(not(feature = "session-unicast-accept"))]
    {
        let _ = link;
        false
    }
}

/// Whether `link` put an end to another of its peer's at the same address, which is not gone yet
/// (`SessionDatagramLink::behind_another`): never in a build that only dials.
pub fn behind_another<L: ?Sized + SessionDatagramLink>(link: &L) -> bool {
    #[cfg(feature = "session-unicast-accept")]
    {
        link.behind_another()
    }
    #[cfg(not(feature = "session-unicast-accept"))]
    {
        let _ = link;
        false
    }
}

/// A face's link through which the session's half of the link is lent to a send, by a try of the
/// place that holds it apart from the session's state ([`SiteWire`]), which is never waited for.
pub trait LendsSession: FaceWire {
    /// The session's half of the link.
    type Session;

    /// `f` on the session when it is reached now; [`Lend::Held`], with `f` not run, while
    /// another holder has the link's place, and [`Lend::Empty`] while the place holds no session.
    fn try_session<U>(&self, f: impl FnOnce(&Self::Session) -> U) -> Lend<U>;
}

/// The parts of one face's link that the face's place holds ([`FaceSite`]): the session's half of
/// the link and a handle on the link's facts, each a field of theirs, while the link is up or in
/// its handshake. The end of the link's session is its row's ([`SiteRow::end`]), and what its owner
/// waits on is its record's ([`PlacedLink`]), so the parts keep neither.
pub trait WireParts: FaceParts {
    /// The session's half of the link.
    type Session: FaceSession;

    /// The link the parts hold, while they hold one.
    fn link(&self) -> Option<LentLink<'_, Self::Session>>;

    /// What wakes the reader that waits on the parts' link, woken as a holder of the place leaves
    /// a write owed on a link that owed none ([`FaceSite::tell_written`]), or lets go of a place
    /// the reader found held ([`FaceSite::tell_reader_or_next`]). The provided form wakes
    /// none: a reader that makes every send itself is in no wait as it makes one.
    fn reader(&self) -> Option<&core::task::Waker> {
        None
    }

    /// Another that asked the same of the place's holder ([`FaceSite::tell_reader_or_next`]), woken
    /// beside [`Self::reader`]: a group's row has the thread that keeps the group and its read.
    fn reader_beside(&self) -> Option<&core::task::Waker> {
        None
    }

    /// The parts' holder lets go of their place: where each write ends in its call, whether the rest
    /// of a frame stands first in their link (`BoxedLinkDriver::leaves_rest`) is told its read, which
    /// waits for the link's room and writes the rest on. The provided form tells nothing.
    #[cfg(not(wz_link_owes))]
    fn tell_rest(&self) {}

    /// Whether a read of the parts' link that found the place held asks its holder to wake it
    /// ([`FaceSite::tell_reader_or_next`]). Parts whose reader asks none leave the let go of a
    /// place carrying no tell, so a build that never answers past a held place holds none of it.
    const TELLS_READER: bool = false;

    /// Whether the faces of the parts' session share its send lock, which a send takes before it
    /// tries a face's place: each hold of the place that a send could meet is then made under that
    /// lock or the session's, checked in a debug build
    /// ([`RankHeld::check_place_under_send_lock`]).
    const UNDER_SEND_LOCK: bool = false;

    /// What the record of the parts' link keeps of what the link counts
    /// ([`PlacedLink::counted_by`]).
    #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
    type Count: MessageCount;
}

/// A face's link as a lend of its place reaches it ([`WireParts::link`]): the parts' session half
/// and their handle on the link's facts. The link is reached behind the table of its facts alone: a
/// holder of the place never steps it, so the entries only a step reaches (the receive among them)
/// are not kept alive by the place.
pub struct LentLink<'a, S> {
    /// The session's half of the link: what the session sends over it goes through.
    pub session: &'a S,
    /// The facts of the link the session's step reads ([`LinkReadiness`]).
    pub facts: &'a dyn LinkReadiness,
}

impl<S: FaceSession> LentLink<'_, S> {
    /// Whether the link owes its stack the rest of a frame it was handed, as a holder of the
    /// place tells it as it lets go: `None` while another holder has the link's send half, which
    /// tells its own write ([`SessionDatagramLink::owes_write_if_free`]).
    #[cfg(wz_link_owes)]
    fn owes_write_if_free(&self) -> Option<bool> {
        self.facts.fact_owes_write_if_free()
    }

    /// [`FaceWire::close`].
    fn close(&self) {
        if self.session.established() {
            self.session.end();
        }
    }

    /// [`FaceWire::tell_close`].
    fn tell_close(&self) {
        if self.session.established() {
            self.session.tell_end();
        }
    }

    /// [`FaceWire::write_owed_now`], by a holder of the place: what a step of a batch window
    /// that holds each face's place alone writes of the link's debt under that hold. The link
    /// writes what it owes first: the session's kept batches wait behind it.
    #[cfg(wz_link_owes)]
    pub fn write_owed_now(&self) -> Result<(), LostCause> {
        let wrote = self.facts.fact_write_owed_now();
        self.session.offer_kept();
        wrote
    }

    /// [`FaceWire::close_turn`].
    // Told first, which a link told already ignores: a link whose place another thread held at the
    // tell would otherwise be drained and ended with no Close. The kept batches are offered next:
    // they stand ahead of the Close the session handed over behind them, so a link that took all
    // it held before them has not written its Close.
    fn close_turn(&self, now_us: u64) -> CloseTurn {
        if !self.session.established() {
            return CloseTurn::Ended;
        }
        #[cfg(any(test, wz_closes_by_turns))]
        {
            self.session.tell_end();
            self.session.offer_kept();
            match self.facts.fact_close_turn(now_us) {
                CloseTurn::Asks if CloseQuestion::MAY_ASK => self.write_asked(now_us),
                turn => turn,
            }
        }
        // A build whose every table holds one face, closed by no turns: the link's own end is its
        // whole close (`FacePlaces::closes_side_by_side`).
        #[cfg(not(any(test, wz_closes_by_turns)))]
        {
            let _ = now_us;
            self.session.end();
            CloseTurn::Ended
        }
    }

    /// [`FaceWire::read_out_turn`].
    #[cfg(any(test, wz_closes_by_turns))]
    fn read_out_turn(&self, now_us: u64) -> CloseTurn {
        if !self.session.established() {
            return CloseTurn::Ended;
        }
        match self.facts.fact_read_out_turn(now_us) {
            CloseTurn::Asks if CloseQuestion::MAY_ASK => self.hear_asked(now_us),
            turn => turn,
        }
    }

    /// The turn of [`Self::close_turn`] that writes what the session asked through the link.
    // Out of line, as the one below: no close of a session that only waits comes here.
    #[cfg(any(test, wz_closes_by_turns))]
    #[cold]
    #[inline(never)]
    fn write_asked(&self, now_us: u64) -> CloseTurn {
        self.session
            .end_question()
            .map_or(CloseTurn::Held, |question| {
                let writes = CloseAsks::Writes(&question);
                self.facts.fact_asking_turn(writes, now_us)
            })
    }

    /// The turn of [`Self::read_out_turn`] that hears the answer to it.
    #[cfg(any(test, wz_closes_by_turns))]
    #[cold]
    #[inline(never)]
    fn hear_asked(&self, now_us: u64) -> CloseTurn {
        self.session
            .answer_awaited()
            .map_or(CloseTurn::Held, |answer| {
                let hears = CloseAsks::Hears(&answer);
                self.facts.fact_asking_turn(hears, now_us)
            })
    }

    /// [`FaceWire::step_due_ms`].
    #[cfg(wz_link_steps)]
    pub fn step_due_ms(&self) -> Option<u64> {
        self.facts.fact_step_due_ms()
    }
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

/// The bit of a site's next change that is its link's close: told through the link's own close
/// ([`LentLink::close`]), so why the link closes is the link's to say, and nowhere else.
const NEXT_CLOSE: u8 = 1;

/// The bit of a site's next change that lets go of the parts the place holds, as the face's link
/// goes.
const NEXT_EMPTY: u8 = 1 << 1;

/// The bit of a site's next change that wakes the link's reader, whose read found the place held
/// and left what it would have written under it to come back to once the place is free
/// ([`FaceSite::tell_reader_or_next`]).
const NEXT_TELL: u8 = 1 << 2;

/// The bit of a site's next change that tells its link's peer the link ends, the link read on
/// ([`FaceSession::tell_end`]). No bit in a build that ends no link so.
const NEXT_END: u8 = if cfg!(feature = "listen") { 1 << 3 } else { 0 };

/// A link not told its end ([`SiteFacts::told_end`]).
#[cfg(feature = "listen")]
const NOT_TOLD: u8 = 0;

/// A link told its end: its peer is told by whoever told it, or by the place's holder.
#[cfg(feature = "listen")]
const TOLD: u8 = 1;

/// A link told its end, whose peer the program's step is to tell ([`SiteSend::write_left`]): the
/// place was reached on a thread that writes nothing to the program.
#[cfg(all(feature = "listen", feature = "app-link"))]
const TELL_LEFT: u8 = 2;

/// The bits of a site's next change.
const NEXT_CARRIED: u8 = NEXT_CLOSE | NEXT_EMPTY | NEXT_TELL | NEXT_END;

// The change is a note of the place's lock (`wz_host_sync::NotedRawMutex`), whose bits it fits.
const _: () = assert!(NEXT_CARRIED & !wz_host_sync::NOTE_BITS == 0);

/// What a face's place holds: the parts of its link, or, with none, what wakes the reader of the
/// row's links, kept in the room the parts take. The one to wake for a tell is the place's
/// reader, not whatever the place holds now: a tell left while a holder held the place empty is
/// carried out by that holder through what the place keeps ([`FaceSite::tell_reader_or_next`]).
/// The value names its own empty state, so it takes the one niche of the parts that an `Option`
/// of them took, and no more room ([`FaceSite::KEEPS_READER_IN_PLACE`]).
enum InPlace<P: WireParts> {
    /// The parts of the face's link.
    Parts(P),
    /// No parts: the reader of the row's links, where the row was told it or its last parts gave
    /// it.
    Gone(Option<core::task::Waker>),
}

// SAFETY: what keeps the parts from being `Send` is handles whose every other holder is a part of
// the same parts and which they hand none of out (`FaceParts`), and the place's lock lets one
// thread at a time reach them; a waker is `Send`.
unsafe impl<P: WireParts> Send for InPlace<P> {}

/// The parts the place `place` holds, if it holds any.
#[inline(always)]
fn parts_in<P: WireParts>(place: &mut InPlace<P>) -> Option<&mut P> {
    match place {
        InPlace::Parts(held) => Some(held),
        InPlace::Gone(_) => None,
    }
}

/// A face's place for the parts of its link, apart from the session's state, and the next change
/// of it that a holder of a lock the place's holder may wait for (the session's) made while
/// another held the place: the link's close, or its parts let go of. The change is written here,
/// beside the place, and never handed to the caller to make later: whichever holder takes the
/// place next carries it out, as it takes the place and again as it lets go, so each change is
/// made once, by one holder, and no holder writes on a link let go of. A link's parts are put in
/// under a hold of the place taken for that ([`Self::hold_for_placing`]), never left as a change.
/// Beside the place lie the facts of its link that are read with no lend of it ([`SiteFacts`]),
/// cleared whenever the place is given a link or emptied of one, by whoever holds the face's read.
///
/// Laid out as declared (`repr(C)`; `peer_row`, "Lines"): the facts end in the words each step reads,
/// which the place follows.
#[repr(C)]
pub struct FaceSite<K: LockKind, P: WireParts> {
    /// The parts, and in its lock's word the next change: [`NEXT_CLOSE`], [`NEXT_EMPTY`] and
    /// [`NEXT_TELL`], left as a note to the place's holder.
    place: PlaceLock<K, InPlace<P>>,
    /// What the link the place holds is read to be, apart from the place.
    facts: SiteFacts,
}

impl<K: LockKind, P: WireParts> FaceSite<K, P> {
    /// Whether a place of this kind is told to wake its reader (`Self::tell_reader_or_next`):
    /// another thread's send may hold it, and its parts' reader asks it.
    const TELLS: bool = PlaceLock::<K, InPlace<P>>::WAITS && P::TELLS_READER;

    /// The check of a hold that a send of the session could meet, made where the hold is taken
    /// ([`WireParts::UNDER_SEND_LOCK`]). A placing before the link is shared, the let go of a link
    /// and a close are held as they come: a send that meets one writes on no link that stands.
    #[inline(always)]
    fn check_order() {
        if P::UNDER_SEND_LOCK {
            crate::sync::RankHeld::check_place_under_send_lock();
        }
    }

    /// Whether the place keeps its reader in no more room than an `Option` of its parts takes:
    /// what a build asserts of the parts it carries, so a place that keeps its reader grows no
    /// face's row.
    pub const KEEPS_READER_IN_PLACE: bool = core::mem::size_of::<InPlace<P>>()
        == core::mem::size_of::<Option<P>>()
        && core::mem::align_of::<InPlace<P>>() == core::mem::align_of::<Option<P>>();

    /// A place that holds no parts yet, with no change left to it.
    pub fn empty() -> Self {
        Self {
            place: PlaceLock::new(InPlace::Gone(None)),
            facts: SiteFacts::new(),
        }
    }

    /// The facts of the place's link that are read with no lend of the place.
    pub fn facts(&self) -> &SiteFacts {
        &self.facts
    }

    /// Put `parts` in the place, as the face's link is made, and answer the parts it held. What
    /// was left to the link the place held is not the new link's, nor is what it was read to be.
    pub fn hold(&self, parts: P) -> Option<P> {
        let mut held = self.taken_for_another();
        self.facts.clear();
        let last = match core::mem::replace(&mut *held, InPlace::Parts(parts)) {
            InPlace::Parts(last) => Some(last),
            InPlace::Gone(_) => None,
        };
        self.let_go(held);
        last
    }

    /// The place held for a change of its link, waiting for whatever holds it now: what was left
    /// to the last link goes with it, not made, and a change left during the hold is made as it
    /// lets go ([`Self::let_go`]).
    fn taken_for_another(&self) -> PlaceHold<'_, K, InPlace<P>> {
        let (held, left_to_the_last) = self.place.hold_place_noted();
        self.keep_tell(left_to_the_last);
        held
    }

    /// Of `left`, what was left to the link of a place that passes to another link or to none, leave
    /// the tell again with the holder that let the rest go, the caller: who left it waits for the
    /// place and not for the link, and nothing else wakes it.
    #[inline(always)]
    fn keep_tell(&self, left: u8) {
        if Self::TELLS && left & NEXT_TELL != 0 {
            let _held = self.place.leave_held(NEXT_TELL);
        }
    }

    /// Let what was left to the link of the place `held` holds go with it, but a tell
    /// ([`Self::keep_tell`]).
    #[inline(always)]
    fn forget_left(&self, held: &PlaceHold<'_, K, InPlace<P>>) {
        self.keep_tell(PlaceHold::take_notes(held));
    }

    /// Give a place that holds no parts the reader of its row's links, `reader`, so a tell left
    /// before its first parts come is carried out (`Self::tell_reader_or_next`). Asked as the
    /// row's place is first made, before any other thread reaches it, so the try finds the place
    /// free: asked later, it would lose the reader to a place another thread holds, and a tell left
    /// to an empty place would wake nobody. The parts that come after give the place the same
    /// reader as they go.
    pub fn know_reader(&self, reader: Option<core::task::Waker>) {
        if !Self::TELLS {
            return;
        }
        let Some(mut held) = self.place.try_hold_place() else {
            debug_assert!(false, "a place is held before its row is made");
            return;
        };
        if let InPlace::Gone(kept) = &mut *held {
            *kept = reader;
        }
        self.let_go(held);
    }

    /// Put the parts `make` makes in the place, as the face's link is placed, waiting for whatever
    /// holds it now: the placing of a form whose place no other thread holds, made under the one
    /// hold the take of the place is. The parts it held go where they lie, under the hold, and what
    /// was left to the place goes, as does what the last link was read to be.
    pub fn fill(&self, make: impl FnOnce() -> P) {
        let mut held = self.taken_for_another();
        self.fill_held(&mut held, make);
        self.let_go(held);
    }

    /// Put the parts `make` makes in the place `held` holds ([`Self::fill`]): what was left to the
    /// last link so far goes with it.
    #[inline(always)]
    fn fill_held(&self, held: &mut PlaceHold<'_, K, InPlace<P>>, make: impl FnOnce() -> P) {
        self.forget_left(held);
        self.facts.clear();
        **held = InPlace::Parts(make());
    }

    /// Take the parts out of the place, as the face goes; `None` when it held none. The facts of
    /// the link go with it, and what was left to it; the place keeps the parts' reader.
    pub fn take(&self) -> Option<P> {
        let mut held = self.taken_for_another();
        self.forget_left(&held);
        self.facts.clear();
        let parts = Self::parts_go(&mut held);
        self.let_go(held);
        parts
    }

    /// Take the parts out of `place`, which the caller holds, leaving in their room the reader
    /// they gave where the place is told to wake one (`Self::TELLS`); `None` when it held none,
    /// the reader it kept left as it was.
    #[inline(always)]
    fn parts_go(place: &mut InPlace<P>) -> Option<P> {
        let InPlace::Parts(parts) = place else {
            return None;
        };
        let reader = if Self::TELLS {
            parts.reader().cloned()
        } else {
            None
        };
        match core::mem::replace(place, InPlace::Gone(reader)) {
            InPlace::Parts(held) => Some(held),
            InPlace::Gone(_) => None,
        }
    }

    /// Lend the parts to `f`, waiting for whatever holds the place now ([`PlaceLock::with_place`]),
    /// the change left to the place carried out as the lend takes it and as it lets go. `None`,
    /// with `f` not run, while the place holds no parts, or the change let them go.
    pub fn lend<U>(&self, f: impl FnOnce(&mut P) -> U) -> Option<U> {
        let mut held = self.taken();
        let answer = parts_in(&mut held).map(f);
        self.let_go(held);
        answer
    }

    /// Tell the place's facts what a write through `parts`, the parts lent from this site, begun
    /// at `mark` ([`SiteFacts::write_mark`]), left: whether the link owes its stack a write now
    /// ([`SiteFacts::wrote`]). Every holder that may write the link tells it as it lets go;
    /// nothing is told while the read has the link's send half, as its step's tell follows
    /// (`told_owes`). A write left owed on a link that owed none wakes the link's reader
    /// ([`WireParts::reader`]), whose wait under way was made for input alone: it waits for the
    /// link's room from then on and writes the rest, which no other holder need ever come to do.
    #[inline]
    #[cfg(wz_link_owes)]
    pub fn tell_written(&self, mark: WriteMark, parts: &P) {
        tell_parts(parts, &self.facts, mark);
    }

    /// [`Self::lend`] that waits for nothing ([`PlaceLock::try_with_place`]).
    #[inline]
    pub fn try_lend<U>(&self, f: impl FnOnce(&mut P) -> U) -> Lend<U> {
        self.lend_where(false, f)
    }

    /// [`Self::lend`] where `waits`, which never answers [`Lend::Held`], and [`Self::try_lend`]
    /// elsewhere: the one body of `f` of a sender that tries its faces and waits for the last.
    pub fn lend_where<U>(&self, waits: bool, f: impl FnOnce(&mut P) -> U) -> Lend<U> {
        let held = if waits {
            Some(self.taken())
        } else {
            self.taken_if_free()
        };
        let Some(mut held) = held else {
            // Whoever holds the place makes a change left to it as it lets go.
            return Lend::Held;
        };
        let answer = parts_in(&mut held).map(f);
        self.let_go(held);
        answer.map_or(Lend::Empty, Lend::Lent)
    }

    /// The place held, waiting for whatever holds it now, the change left to it carried out first,
    /// so the holder reaches no link let go of: given back through [`Self::let_go`].
    // Each hold of a place another thread may hold takes it through one body, its lock's take and
    // its look at the word; a flag's take is as short as the call, so it stays where it is made.
    #[inline(always)]
    fn taken(&self) -> PlaceHold<'_, K, InPlace<P>> {
        if PlaceLock::<K, InPlace<P>>::WAITS {
            self.taken_called()
        } else {
            self.taken_here()
        }
    }

    /// [`Self::taken`] as a call.
    #[inline(never)]
    fn taken_called(&self) -> PlaceHold<'_, K, InPlace<P>> {
        self.taken_here()
    }

    /// [`Self::taken`] where it is made.
    #[inline(always)]
    fn taken_here(&self) -> PlaceHold<'_, K, InPlace<P>> {
        Self::check_order();
        let (mut held, left) = self.place.hold_place_noted();
        if left != 0 {
            self.carry_out(&mut held, left);
        }
        held
    }

    /// [`Self::taken`] that waits for nothing ([`PlaceLock::try_hold_place`]): `None` while
    /// another thread holds the place or the calling thread is inside a hold of it.
    #[inline(always)]
    fn taken_if_free(&self) -> Option<PlaceHold<'_, K, InPlace<P>>> {
        if PlaceLock::<K, InPlace<P>>::WAITS {
            self.taken_if_free_called()
        } else {
            self.taken_if_free_here()
        }
    }

    /// [`Self::taken_if_free`] as a call.
    #[inline(never)]
    fn taken_if_free_called(&self) -> Option<PlaceHold<'_, K, InPlace<P>>> {
        self.taken_if_free_here()
    }

    /// [`Self::taken_if_free`] where it is made: a place found free keeps no change.
    #[inline(always)]
    fn taken_if_free_here(&self) -> Option<PlaceHold<'_, K, InPlace<P>>> {
        Self::check_order();
        self.place.try_hold_place()
    }

    /// Let the place go that `held` holds, each change left while it was held carried out first:
    /// the release fails on one and is handed it ([`PlaceHold::let_go_noted`]), so none is left in
    /// a window after the holder's last look.
    // A flag's let go is as short as the call where it tells nothing of the link.
    #[inline(always)]
    fn let_go(&self, held: PlaceHold<'_, K, InPlace<P>>) {
        if PlaceLock::<K, InPlace<P>>::WAITS || cfg!(not(wz_link_owes)) {
            self.let_go_called(held);
        } else {
            self.let_go_here(held);
        }
    }

    /// [`Self::let_go`] as a call.
    #[inline(never)]
    fn let_go_called(&self, held: PlaceHold<'_, K, InPlace<P>>) {
        self.let_go_here(held);
    }

    /// [`Self::let_go`] where it is made.
    #[inline(always)]
    fn let_go_here(&self, held: PlaceHold<'_, K, InPlace<P>>) {
        // A send that waited in the link may have read it ahead, where one thread sends and reads.
        #[cfg(wz_waits_in_call)]
        if !PlaceLock::<K, InPlace<P>>::WAITS {
            if let InPlace::Parts(parts) = &*held {
                if let Some(link) = parts.link() {
                    tell_held(&self.facts, &link);
                }
            }
        }
        if Self::TELLS && self.facts.behind_chain() {
            self.chain_over(&held);
        }
        #[cfg(not(wz_link_owes))]
        if let InPlace::Parts(parts) = &*held {
            parts.tell_rest();
        }
        if let Err((held, left)) = PlaceHold::let_go_noted(held) {
            self.carry_left(held, left);
        }
    }

    /// The change `left` a let go of `held` was handed: made, and the place let go of again,
    /// until a release finds none left. A tell is made once the place is free: a reader woken under
    /// the hold may find it held yet and tell this holder again before its next release, which then
    /// fails on that tell, for as long as the reader waits. Out of line and cold: a change is left
    /// only where a holder of the session's lock found the place held.
    #[cold]
    #[inline(never)]
    fn carry_left(&self, mut held: PlaceHold<'_, K, InPlace<P>>, mut left: u8) {
        // The waker's record may lie in the row this place does, which the borrow of the place
        // keeps past its release.
        let mut readers = [None, None];
        loop {
            if Self::TELLS && left & NEXT_TELL != 0 {
                // Read ahead of the change, which may let go of the parts that give it.
                readers = match &*held {
                    InPlace::Parts(parts) => [parts.reader(), parts.reader_beside()],
                    InPlace::Gone(reader) => [reader.as_ref(), None],
                }
                .map(Option::<&core::task::Waker>::cloned);
            }
            self.carry_out(&mut held, left & !NEXT_TELL);
            match PlaceHold::let_go_noted(held) {
                Ok(()) => break,
                Err((back, more)) => (held, left) = (back, more),
            }
        }
        for reader in readers.into_iter().flatten() {
            reader.wake();
        }
    }

    /// Close the link: at once when the place is free now, else by its holder as it lets go. Two
    /// closes left before one is made are told as one.
    #[cfg(test)]
    fn close_or_next(&self) {
        self.leave_while(NEXT_CLOSE, || true);
    }

    /// Make the change `bits`: at once when the place is free now and `may` answers so under it,
    /// else by its holder as it lets go. Two left before one is made are told as one. `false`, with
    /// nothing made, where the place was free and `may` answered no.
    #[inline(always)]
    fn leave_while(&self, bits: u8, may: impl FnOnce() -> bool) -> bool {
        let Some(held) = self.place.leave(bits) else {
            return true;
        };
        let may = may();
        self.left_free(held, if may { bits } else { 0 });
        may
    }

    /// Wake the link's reader once the place is free, as a read that found it held asks: at once
    /// when it is free now, else by its holder as it lets go. The read waits on nothing for it
    /// meanwhile, and comes back to what it left once woken. Asked only of a place another
    /// thread's send may hold (`PlaceLock::WAITS`): a read of one thread is never behind a send
    /// it would wait for, and a kind of one thread carries no tell. Asked only of parts that say
    /// their reader asks it (`WireParts::TELLS_READER`), whose holders carry it out: through the
    /// parts the place holds, or, while it holds none, through the reader its last parts gave or
    /// its row was told (`Self::know_reader`), so a holder of the empty place wakes it too.
    pub fn tell_reader_or_next(&self) {
        const { assert!(Self::TELLS) };
        Self::check_order();
        self.leave(NEXT_TELL);
    }

    /// Have the read of the face's link wait for the chain its send place keeps rather than for room
    /// the link may have, where what the read owes was refused behind the chain of a sender that
    /// waits itself ([`FaceSession::keeps_waiting_chain`]): said by a holder of the place that found
    /// the link keeps one. The chain ends under a hold of the place alone, whose let go wakes the
    /// read (`Self::chain_over`), so none ends unseen between this and the read's wait.
    pub fn stands_behind_chain(&self) {
        const { assert!(Self::TELLS) };
        self.facts.set_behind_chain(true);
    }

    /// The let go of `held` finds the read behind a chain: once the link keeps it no more, the
    /// read is left the tell this holder carries out as it lets go (`Self::carry_left`).
    #[cold]
    #[inline(never)]
    fn chain_over(&self, held: &PlaceHold<'_, K, InPlace<P>>) {
        if let InPlace::Parts(parts) = &**held {
            if parts
                .link()
                .is_some_and(|link| link.session.keeps_waiting_chain())
            {
                return;
            }
        }
        self.facts.set_behind_chain(false);
        let _held = self.place.leave_held(NEXT_TELL);
    }

    /// Whether another holder has the place now, a tell then left with it
    /// ([`Self::tell_reader_or_next`]): what a read asks once it knows it leaves something owed,
    /// so it waits for that holder ([`ReadFacts::waits_for_place`]) and not for room its link may
    /// have. A place found free is left so with nothing told, never held for an instant: a send that
    /// tries it beside the read would find it held and be lost, with no holder to wait for. What is
    /// owed then waits for room, and a wait that finds some brings the read back to a free place.
    #[must_use = "a read that owes waits for the holder only where its facts say so"]
    pub fn tell_reader_if_held(&self) -> bool {
        const { assert!(Self::TELLS) };
        self.place.leave_held(NEXT_TELL)
    }

    /// Tell the facts what the read's step of `link`, begun at `mark`, left owed on it
    /// ([`SiteFacts::read_wrote`]), and have `told`, what the read tells of the link next, wait
    /// for the holder of the link's send half where another has it. That holder holds this place
    /// and tells what it left as it lets go: the read leaves it a tell, so it wakes the read then
    /// ([`Self::tell_reader_or_next`]), and the read waits on the link's input alone meanwhile
    /// ([`ReadFacts::waits_for_place`]). A wait for the room the facts still owe would end at
    /// once on a link with room, and the read would turn again without sleeping while the holder
    /// waits for a turn to finish its write. A place found free meanwhile has no holder to wait for,
    /// and is not held for the tell ([`Self::tell_reader_if_held`]): the one that wrote told what it
    /// left before it let go. A kind no other thread holds, or parts whose holders wake no reader,
    /// leave `told` as it is.
    #[cfg(wz_link_owes)]
    pub fn read_wrote<L: ?Sized + SessionDatagramLink>(
        &self,
        mark: WriteMark,
        link: &L,
        told: &mut ReadFacts,
    ) {
        if self.facts.read_wrote(mark, link) || !Self::TELLS {
            return;
        }
        core::hint::cold_path();
        told.waits_for_place = self.place.leave_held(NEXT_TELL);
    }

    /// Let go of the parts the place holds, as the face's link goes, where the caller holds a lock
    /// a holder of the place may wait for (the session's), so it waits for nothing: at once when
    /// the place is free now, else by whichever holder has it, as it lets go, the calling thread's
    /// own hold included. No holder writes on the link after: one that takes the place later lets
    /// the parts go as it takes it. The parts are dropped where they lie, under the hold, so a part
    /// whose drop tried the place would find it held rather than reach the parts it is part of.
    /// Asked by the holder of the face's read, which forgets the link's facts here, on its own
    /// thread ([`SiteFacts::forget_link`]): the holder that makes the let go later writes the
    /// write counts alone.
    pub fn empty_or_next(&self) {
        self.facts.forget_link();
        self.leave(NEXT_EMPTY);
    }

    /// [`Self::empty_or_next`] asked by a caller that does not hold the face's read, whose holder
    /// forgot the link's facts as it let the link go ([`SiteFacts::forget_link`]): the parts
    /// alone go, and nothing of the read's facts is written.
    pub fn empty_parts_or_next(&self) {
        self.leave(NEXT_EMPTY);
    }

    /// Leave `bits` of the next change to the place's holder, which makes it as it lets go, or
    /// make it now under the place where none holds it: one exchange of the place's lock decides
    /// which (`wz_host_sync::NotedRawMutex::leave`).
    fn leave(&self, bits: u8) {
        if let Some(held) = self.place.leave(bits) {
            self.left_free(held, bits);
        }
    }

    /// Make the change `bits` left to a place no holder had, under the hold `held` its leave
    /// took, and let go of it.
    #[inline(always)]
    fn left_free(&self, mut held: PlaceHold<'_, K, InPlace<P>>, bits: u8) {
        if PlaceLock::<K, InPlace<P>>::WAITS {
            self.carry_out(&mut held, bits);
        } else {
            self.carry_here(&mut held, bits);
        }
        self.let_go(held);
    }

    /// Whether a change is left to the place's holder.
    #[cfg(test)]
    fn holds_next(&self) -> bool {
        self.place.noted() & NEXT_CARRIED != 0
    }

    /// The place held for a placing of a link, waiting for whatever holds it now: taken before a
    /// lock a holder of the place may wait for (the session's), so the placing made under that
    /// lock lets the last link's parts go and puts the next link's in with no try and no wait. The
    /// change left to the place is carried out as it is taken.
    pub fn hold_for_placing(&self) -> SitePlacing<'_, K, P> {
        SitePlacing {
            site: self,
            hold: ManuallyDrop::new(self.taken()),
        }
    }

    /// [`Self::hold_for_placing`] that waits for nothing: `None` while another thread holds the
    /// place or the calling thread is inside a hold of it ([`PlaceLock::try_with_place`]).
    pub fn try_hold_for_placing(&self) -> Option<SitePlacing<'_, K, P>> {
        Some(SitePlacing {
            site: self,
            hold: ManuallyDrop::new(self.taken_if_free()?),
        })
    }

    /// Carry out the change `next` on the parts `place` holds, if any: the close first, through
    /// the parts' wire, then the let go of the parts, dropped where they lie under the hold, so a
    /// part whose drop tried the place would find it held. Out of line: one body for the change a
    /// take was handed, the one a let go was handed and, where another thread may hold the place,
    /// the one made at once ([`Self::leave`]).
    #[inline(never)]
    fn carry_out(&self, place: &mut InPlace<P>, next: u8) {
        self.carry_here(place, next);
    }

    /// [`Self::carry_out`] where it is made: in a leave of a place no other thread holds, made in
    /// the leave as its let go is (`Self::let_go_here`).
    #[inline(always)]
    fn carry_here(&self, place: &mut InPlace<P>, next: u8) {
        let Some(parts) = parts_in(place) else {
            // A tell left while the place held no parts wakes the reader the place keeps: the
            // reader of its row's links, which a placing that found the place held waits on.
            if Self::TELLS && next & NEXT_TELL != 0 {
                if let InPlace::Gone(Some(reader)) = place {
                    reader.wake_by_ref();
                }
            }
            return;
        };
        if next & (NEXT_CLOSE | NEXT_END) != 0 {
            close_held(parts, &self.facts, next & NEXT_CLOSE != 0);
        }
        // Only a kind another thread's send holds is told (`Self::tell_reader_or_next`).
        if Self::TELLS && next & NEXT_TELL != 0 {
            wake_reader(parts);
        }
        if next & NEXT_EMPTY != 0 {
            // The read's facts are the read's to forget (`Self::empty_or_next`): this holder may
            // be another thread, beside the read's tells.
            #[cfg(wz_link_owes)]
            self.facts.forget_writes();
            // Dropped where they lie, under the hold.
            drop(Self::parts_go(place));
        }
    }
}

/// The place of a face's link held for a placing ([`FaceSite::hold_for_placing`]): the last
/// link's parts let go of and the next link's put in under one hold, so no holder of the place
/// reaches it between, and the change left to the place carried out as the hold lets go.
pub struct SitePlacing<'a, K: LockKind, P: WireParts> {
    site: &'a FaceSite<K, P>,
    /// Let go of in the placing's drop, once the change left meanwhile is made.
    hold: ManuallyDrop<PlaceHold<'a, K, InPlace<P>>>,
}

impl<K: LockKind, P: WireParts> SitePlacing<'_, K, P> {
    /// Carry out what was left to the place since the hold took it, the close of its link among it:
    /// asked before the holder lets the link go ([`Self::empty`]), which takes with it what is left.
    pub fn carry_left(&mut self) {
        let left = PlaceHold::take_notes(&self.hold);
        if left != 0 {
            self.site.carry_out(&mut self.hold, left);
        }
    }

    /// Close the link as its session's close does, by the thread that steps the session: what another
    /// thread left it is written, the Close behind it, and what the program takes none of is given
    /// up. That thread held the place as the session's links were closed, and closed nothing itself
    /// (`close_held`). A link closed by then is told and written nothing again.
    #[cfg(feature = "app-link")]
    pub fn close_left(&mut self) {
        let Some(link) = parts_in(&mut self.hold).and_then(|parts| P::link(parts)) else {
            return;
        };
        if link.session.left_to_step() {
            return;
        }
        link.session.step_writes();
        if let CloseTurn::Owes { .. } = link.close_turn(0) {
            let _ = link.close_turn(u64::MAX);
        }
    }

    /// Let go of the parts the place holds, as the last link goes: dropped where they lie, under
    /// the hold, so a part whose drop tried the place would find it held. The facts of the link go
    /// with it, and what was left to it but a tell, which wakes the reader as the hold lets go.
    pub fn empty(&mut self) {
        self.site.forget_left(&self.hold);
        self.site.facts.clear();
        let place: &mut InPlace<P> = &mut self.hold;
        drop(FaceSite::<K, P>::parts_go(place));
    }

    /// Put the parts `make` makes in the place, as the face's link is placed: the parts it held go
    /// where they lie, and what was left to the place goes, as does what the last link was read to
    /// be.
    pub fn fill(&mut self, make: impl FnOnce() -> P) {
        self.site.fill_held(&mut self.hold, make);
    }
}

impl<K: LockKind, P: WireParts> Drop for SitePlacing<'_, K, P> {
    fn drop(&mut self) {
        // SAFETY: the hold is taken here alone, once, and is not reached after: the placing is
        // being dropped.
        self.site
            .let_go(unsafe { ManuallyDrop::take(&mut self.hold) });
    }
}

impl<K: LockKind, P: WireParts> FaceSite<K, P> {
    /// A send on the link as a value ([`SiteSend`]): a hold of the parts that waits for whatever
    /// holds the place now and carries out the change left to the place as it takes it and as it
    /// drops, as a lend of them does. `None` while the place holds no parts.
    // Out of line, as the send's drop is: every operation's hold of a face and every leg of a
    // publish take the place through this one body.
    #[inline(never)]
    pub fn hold_send(&self) -> Option<SiteSend<'_, K, P>> {
        Self::check_order();
        let (mut held, left) = self.place.hold_place_noted();
        if left != 0 {
            self.carry_out(&mut held, left);
        }
        if parts_in(&mut held).is_none() {
            self.let_go_called(held);
            return None;
        }
        // Taken once the place is held, so the count it marks is of the writes before this one.
        #[cfg(wz_link_owes)]
        let mark = self.facts.write_mark();
        const { SiteSend::<K, P>::IN_TWO_REGISTERS };
        Some(SiteSend {
            site: self,
            held: ManuallyDrop::new(PlaceHold::keep(held)),
            _lent: core::marker::PhantomData,
            #[cfg(wz_link_owes)]
            mark,
        })
    }

    /// [`Self::hold_send`] that waits for no longer than `wait_ns` (none of it on a place whose
    /// take never waits): [`Lend::Held`] once that time ran out with another thread holding the
    /// place, and [`Lend::Empty`] while it holds no parts.
    // Out of line: a send that finds its place free never enters it.
    #[cold]
    #[inline(never)]
    pub fn hold_send_within(&self, wait_ns: u64) -> Lend<SiteSend<'_, K, P>> {
        Self::check_order();
        let Some((mut held, left)) = self.place.hold_place_noted_for(wait_ns) else {
            return Lend::Held;
        };
        if left != 0 {
            self.carry_out(&mut held, left);
        }
        self.lent_send(held)
    }

    /// The send `held`, a hold of the place just taken with no change left to it, is:
    /// [`Lend::Empty`], the place let go of, while it holds no parts.
    #[inline(always)]
    fn lent_send<'a>(&'a self, mut held: PlaceHold<'a, K, InPlace<P>>) -> Lend<SiteSend<'a, K, P>> {
        if parts_in(&mut held).is_none() {
            self.let_go(held);
            return Lend::Empty;
        }
        #[cfg(wz_link_owes)]
        let mark = self.facts.write_mark();
        Lend::Lent(SiteSend {
            site: self,
            held: ManuallyDrop::new(PlaceHold::keep(held)),
            _lent: core::marker::PhantomData,
            #[cfg(wz_link_owes)]
            mark,
        })
    }

    /// The end of a send held as a value ([`SiteSend`]): what it wrote told, and its hold, kept as
    /// `held`, let go of.
    ///
    /// # Safety
    /// As for [`PlaceLock::held_again`] of the site's place.
    // Out of line: every send held as a value lets the place go through this one body, which is
    // every other hold's where it has no write to tell.
    #[cfg_attr(wz_link_owes, inline(never))]
    #[cfg_attr(not(wz_link_owes), inline(always))]
    unsafe fn send_ends(&self, held: RankHeld, #[cfg(wz_link_owes)] mark: WriteMark) {
        // SAFETY: the caller's contract.
        let held = unsafe { self.place.held_again(held) };
        #[cfg(wz_link_owes)]
        let mut held = held;
        #[cfg(wz_link_owes)]
        if let Some(parts) = parts_in(&mut held) {
            self.tell_written(mark, parts);
        }
        #[cfg(wz_link_owes)]
        self.let_go_here(held);
        #[cfg(not(wz_link_owes))]
        self.let_go_called(held);
    }

    /// [`Self::hold_send`] that waits for nothing ([`PlaceLock::try_hold_place`]): the send,
    /// [`Lend::Empty`] while the place holds no parts, and [`Lend::Held`] while another thread
    /// holds the place or the calling thread is inside a hold of it.
    // A place another thread may hold is tried through one body, a view's act on the link and a
    // lend of its session among its callers; a flag's try is as short as the call, so it stays
    // where it is made, as `Self::taken_if_free` does.
    #[inline(always)]
    pub fn try_hold_send(&self) -> Lend<SiteSend<'_, K, P>> {
        if PlaceLock::<K, InPlace<P>>::WAITS {
            self.try_hold_send_called()
        } else {
            self.try_hold_send_here()
        }
    }

    /// [`Self::try_hold_send`] as a call.
    #[inline(never)]
    fn try_hold_send_called(&self) -> Lend<SiteSend<'_, K, P>> {
        self.try_hold_send_here()
    }

    /// [`Self::try_hold_send`] where it is made.
    #[inline(always)]
    fn try_hold_send_here(&self) -> Lend<SiteSend<'_, K, P>> {
        Self::check_order();
        // A place found free keeps no change.
        match self.place.try_hold_place() {
            Some(held) => self.lent_send(held),
            None => Lend::Held,
        }
    }
}

/// A send on a face's link held as a value ([`FaceSite::hold_send`]): the parts, held until the
/// send drops, and the change left to the place meanwhile carried out as it lets go, as a lend of
/// them carries it out. The site is what names the place held, so a send is handed back by
/// [`FaceSite::hold_send`] in two registers and is never put together in its caller's frame.
pub struct SiteSend<'a, K: LockKind, P: WireParts> {
    site: &'a FaceSite<K, P>,
    /// The hold of the site's place, kept as its mark alone ([`PlaceHold::keep`]) and made again in
    /// the send's drop, which lets it go once the change left meanwhile is made.
    held: ManuallyDrop<RankHeld>,
    /// The place's value, reached through the hold: shared between threads only where it may be.
    _lent: core::marker::PhantomData<&'a mut InPlace<P>>,
    /// The count of the link's writes as the send took the place ([`FaceSite::tell_written`]).
    #[cfg(wz_link_owes)]
    mark: WriteMark,
}

impl<K: LockKind, P: WireParts> SiteSend<'_, K, P> {
    /// A debug build's mark of the hold is words of its own.
    const IN_TWO_REGISTERS: () = assert!(
        core::mem::size_of::<RankHeld>() != 0
            || core::mem::size_of::<Option<Self>>() <= 2 * core::mem::size_of::<usize>()
    );

    /// What the place holds.
    #[inline(always)]
    fn place(&self) -> &InPlace<P> {
        // SAFETY: the send holds the place until it drops, so nothing else reaches the value, and
        // the borrow of the send keeps every other reach through it out.
        unsafe { &*self.site.place.value_ptr() }
    }

    /// [`Self::place`], to be written.
    #[inline(always)]
    fn place_mut(&mut self) -> &mut InPlace<P> {
        // SAFETY: as for `Self::place`, and the send is borrowed whole.
        unsafe { &mut *self.site.place.value_ptr() }
    }

    /// The link the held parts hold, while they hold one.
    pub fn link(&self) -> Option<LentLink<'_, P::Session>> {
        match self.place() {
            InPlace::Parts(parts) => parts.link(),
            InPlace::Gone(_) => None,
        }
    }

    /// Write what other threads left the program's step, on the thread that makes it, and behind it
    /// the link's end where that was left it too (`close_held`).
    #[cfg(feature = "app-link")]
    pub fn write_left(&self) {
        let Some(link) = self.link() else {
            return;
        };
        link.session.step_writes();
        #[cfg(feature = "listen")]
        {
            let told_end = &self.site.facts.told_end;
            if told_end.load(Ordering::Relaxed) == TELL_LEFT {
                told_end.store(TOLD, Ordering::Relaxed);
                link.tell_close();
                link.session.offer_kept();
            }
        }
    }
}

impl<K: LockKind, P: SendParts> SiteSend<'_, K, P> {
    /// The send part; `None` only for parts the place no longer holds, which a hold never finds.
    pub fn tx(&mut self) -> Option<&mut P::Tx> {
        parts_in(self.place_mut()).map(SendParts::tx)
    }
}

impl<K: LockKind, P: WireParts> Drop for SiteSend<'_, K, P> {
    // Handed on by value, so a send dropped where it was held is never written to a frame.
    #[inline(always)]
    fn drop(&mut self) {
        // SAFETY: the hold's mark is taken here alone, once, and is not reached after: the send is
        // being dropped.
        let held = unsafe { ManuallyDrop::take(&mut self.held) };
        // SAFETY: the mark is of this send's hold of the site's place, kept as the send was made and
        // made again nowhere else.
        unsafe {
            self.site.send_ends(
                held,
                #[cfg(wz_link_owes)]
                self.mark,
            );
        }
    }
}

/// Close the link of `parts` ([`FaceSite::carry_out`]), or, but for `whole`, tell its peer it
/// ends and leave it read. What a thread makes whose sends wait for the program's step is left to
/// the program's own thread, which alone writes what the link holds: a close to the session's
/// ([`SitePlacing::close_left`]), a tell to the link's next step ([`SiteSend::write_left`]).
// Out of line and cold: a close is left only where the place was found held, so every hold of a
// site keeps inline only its look at the word.
#[cold]
#[inline(never)]
// A close writes the link (it tells the peer), so what it left owed is told to the site's facts as
// a send's is (`FaceSite::tell_written`).
fn close_held<P: WireParts>(parts: &P, facts: &SiteFacts, whole: bool) {
    #[cfg(wz_link_owes)]
    let mark = facts.write_mark();
    if let Some(link) = parts.link() {
        #[cfg(feature = "app-link")]
        let left = link.session.left_to_step();
        #[cfg(not(feature = "app-link"))]
        let left = false;
        if whole {
            if left {
                return;
            }
            link.close();
        } else if left {
            #[cfg(all(feature = "listen", feature = "app-link"))]
            facts.told_end.store(TELL_LEFT, Ordering::Relaxed);
        } else {
            link.tell_close();
            link.session.offer_kept();
        }
    }
    #[cfg(wz_link_owes)]
    tell_parts(parts, facts, mark);
    #[cfg(not(wz_link_owes))]
    let _ = facts;
}

/// Tell `facts` what a write through `parts` begun at `mark` left ([`FaceSite::tell_written`]).
#[inline]
#[cfg(wz_link_owes)]
fn tell_parts<P: WireParts>(parts: &P, facts: &SiteFacts, mark: WriteMark) {
    if told_owes(parts).is_some_and(|owes| facts.wrote(mark, owes)) {
        core::hint::cold_path();
        // Told of the link's due as well, for a step that reads the dues alone.
        if let Some(link) = parts.link() {
            link.session.begins_to_owe();
        }
        wake_reader(parts);
    }
}

/// Tell `facts` the input `link` holds, read ahead by a send of the thread that reads the link:
/// taken off the stack, no wait on the stack finds it. Nothing where they say so already, nor of a
/// link in its handshake, whose own steps read it.
#[cfg(any(wz_link_owes, wz_waits_in_call))]
fn tell_held<S>(facts: &SiteFacts, link: &LentLink<'_, S>) {
    let told = facts.read();
    if told.established && !told.holds_input && link.facts.fact_holds_input() {
        facts.tell(ReadFacts {
            holds_input: true,
            ..told
        });
    }
}

/// Wake the reader of the link of `parts`, which a holder of their place leaves owing, or which
/// told a place its next holder had taken by then. Inside the hold: a reader that finds it held
/// yet finds the write owed all the same, and tells this holder, which wakes it past the hold
/// (`FaceSite::carry_left`). Out of line
/// and cold: only a link with no room leaves a write owed, and only a read that met a send leaves a
/// tell.
#[cold]
#[inline(never)]
fn wake_reader<P: WireParts>(parts: &P) {
    if let Some(reader) = parts.reader() {
        reader.wake_by_ref();
    }
}

/// What a holder of the parts `parts` tells the place's facts of the writes it made through them
/// ([`SiteFacts::wrote`]): whether their link owes its stack a write, nothing owed where they hold
/// no link, and `None`, nothing to tell, while another holder has the link's send half
/// ([`LentLink::owes_write_if_free`]): that holder tells what it left.
// Out of line: the parts read their link's facts off the link itself, whose answer each teller
// (a send's let-go, a close) would otherwise inline whole.
#[inline(never)]
#[cfg(wz_link_owes)]
fn told_owes<P: WireParts>(parts: &P) -> Option<bool> {
    parts
        .link()
        .map_or(Some(false), |link| link.owes_write_if_free())
}

/// What the read of a face's link tells of it ([`SiteFacts::tell`]) as it last stepped the link's
/// receive: what a view of the face's place ([`SiteWire`]) reads of the link with no lend of the
/// place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadFacts {
    /// Whether the link's handshake has completed ([`FaceSession::established`]).
    pub established: bool,
    /// Whether the link holds input its next step reads without a wait
    /// ([`FaceWire::holds_input`]).
    pub holds_input: bool,
    /// Whether the link's stack holds input it cannot read until another link gives a receive
    /// buffer back ([`FaceWire::waits_for_buffer`]): no wait on the link ends it, and its read
    /// steps it each pass.
    pub waits_for_buffer: bool,
    /// Whether the link's reader left what it writes under the place, or what the holder of the
    /// link's send half owes it, to the place's holder to wake it for
    /// ([`FaceSite::tell_reader_or_next`], `FaceSite::read_wrote`): its read steps it each pass
    /// and reads what its peer sends meanwhile, so the link is waited on for its input, and never
    /// for its room, whatever the reader or the link owes. Told only of a place another thread's
    /// send may hold.
    pub waits_for_place: bool,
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
    /// Whether the link's session ended on a Close its peer sent ([`FaceSession::closed_by_peer`]).
    pub peer_closed: bool,
    /// Whether the link's session refused its peer's answer ([`FaceSession::refused_answer`]).
    pub refused_answer: bool,
    /// Whether the node would answer a second dial otherwise ([`FaceSession::answers_anew`]).
    pub answers_anew: bool,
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
/// The bit of a read's word that is its peer's Close ([`ReadFacts::peer_closed`]).
const READ_PEER_CLOSED: u32 = 1 << 5;
/// The bit of a read's word a face that gave a buffer back sets on a link whose word waits for
/// one ([`SiteFacts::buffer_back`]): the link's input is read at once again, until its read tells
/// anew.
const READ_BUFFER_BACK: u32 = 1 << 6;
/// The bit of a read's word that is its reader's wait for the holder of the face's place
/// ([`ReadFacts::waits_for_place`]).
const READ_WAITS_FOR_PLACE: u32 = 1 << 7;
/// Where a read's word holds its link's Close: the session's word of it, in the byte here.
const READ_CLOSE_SHIFT: u32 = 8;
/// The byte of a read's word its link's Close is held in.
const READ_CLOSE_MASK: u64 = 0xff;
/// The bit of a read's word that is the answer its session refused ([`ReadFacts::refused_answer`]),
/// past the byte of its Close, which it says more than.
const READ_REFUSED_ANSWER: u32 = 1 << 16;
/// The bit of a read's word that is a node that would answer a second dial otherwise
/// ([`ReadFacts::answers_anew`]).
const READ_ANSWERS_ANEW: u32 = 1 << 17;
/// The bit of a read's word that says its link was brought up ahead of the message its peer's open
/// returns by ([`SiteFacts::tell_ahead`]): the read's own word of the link never holds it, so the
/// first one told after moves the link ([`ReadTurn::moves_link`]).
const READ_AHEAD: u32 = 1 << 18;
/// The bits of a read's word that owe its link a step, or a wait on more than its input.
#[cfg(any(feature = "listen", feature = "group"))]
const READ_UNREST: u32 = READ_HOLDS_INPUT
    | READ_WAITS_FOR_BUFFER
    | READ_WAITS_FOR_ROOM
    | READ_STOPPED
    | READ_BUFFER_BACK
    | READ_WAITS_FOR_PLACE;

impl ReadFacts {
    /// What the read tells of an established link that is waited on for its input alone, no Close
    /// staged and none come: what a step that took the input its link held leaves of a link whose
    /// session it did not move ([`SiteFacts::tells_standing`]).
    pub const STANDING: Self = Self {
        established: true,
        holds_input: false,
        waits_for_buffer: false,
        waits_for_place: false,
        waits_for_room: false,
        reads_stopped: false,
        close_word: 0,
        peer_closed: false,
        refused_answer: false,
        answers_anew: false,
    };

    /// What the read tells of `link`, the link it steps, read as the type its pump reads it as,
    /// which `holds_input` to read at once as the walk of it ended (`face_read::Walked::Held`),
    /// whose session is `established` and staged the Close its word `close_word` names
    /// (`CloseReason::word_of`).
    pub fn of_link<L: ?Sized + SessionDatagramLink>(
        link: &L,
        holds_input: bool,
        established: bool,
        close_word: u64,
    ) -> Self {
        Self {
            established,
            holds_input,
            waits_for_buffer: waits_for_buffer(link),
            waits_for_place: false,
            waits_for_room: false,
            reads_stopped: false,
            close_word,
            peer_closed: false,
            refused_answer: false,
            answers_anew: false,
        }
    }

    /// The Close the link's session staged, read off its word ([`Self::close_word`]).
    pub fn close_reason(&self) -> Option<CloseReason> {
        CloseReason::of_word(self.close_word)
    }

    /// The facts as one word, written at once.
    fn word(self) -> u32 {
        // Each bit is a product, so no fact is a branch.
        u32::from(self.established).wrapping_mul(READ_ESTABLISHED)
            | u32::from(self.holds_input).wrapping_mul(READ_HOLDS_INPUT)
            | u32::from(self.waits_for_buffer).wrapping_mul(READ_WAITS_FOR_BUFFER)
            | u32::from(self.waits_for_place).wrapping_mul(READ_WAITS_FOR_PLACE)
            | u32::from(self.waits_for_room).wrapping_mul(READ_WAITS_FOR_ROOM)
            | u32::from(self.reads_stopped).wrapping_mul(READ_STOPPED)
            | u32::from(self.peer_closed).wrapping_mul(READ_PEER_CLOSED)
            | u32::from(self.refused_answer).wrapping_mul(READ_REFUSED_ANSWER)
            | u32::from(self.answers_anew).wrapping_mul(READ_ANSWERS_ANEW)
            // The byte of the mask, so nothing is cut off: the session's words of its reasons fit it.
            | ((self.close_word & READ_CLOSE_MASK) as u32) << READ_CLOSE_SHIFT
    }

    /// The facts `word` holds ([`Self::word`]): a wait for a buffer a buffer came back for since
    /// ([`SiteFacts::buffer_back`]) is input to read at once.
    // Inlined whatever it weighs: most callers read one fact, whose bit is then all that is read, and
    // a call would read every other one for them at each step of a link.
    #[inline(always)]
    fn of_word(word: u32) -> Self {
        let back = word & READ_BUFFER_BACK != 0;
        Self {
            established: word & READ_ESTABLISHED != 0,
            holds_input: word & READ_HOLDS_INPUT != 0 || back,
            waits_for_buffer: word & READ_WAITS_FOR_BUFFER != 0 && !back,
            waits_for_place: word & READ_WAITS_FOR_PLACE != 0,
            waits_for_room: word & READ_WAITS_FOR_ROOM != 0,
            reads_stopped: word & READ_STOPPED != 0,
            close_word: u64::from(word >> READ_CLOSE_SHIFT) & READ_CLOSE_MASK,
            peer_closed: word & READ_PEER_CLOSED != 0,
            refused_answer: word & READ_REFUSED_ANSWER != 0,
            answers_anew: word & READ_ANSWERS_ANEW != 0,
        }
    }
}

/// What a step of a link's receive changed in what its read tells ([`SiteFacts::tell_step`]): the
/// read's word before and as told, compared as words, so a step that changed nothing, as most
/// do, takes none of its facts apart. The turn of no link changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadTurn {
    was: u32,
    now: u32,
}

impl ReadTurn {
    /// Whether the step changed anything the read tells: nothing below holds of one that did not.
    #[inline(always)]
    pub fn is_change(self) -> bool {
        self.was != self.now
    }

    /// Whether the link's session moved: it was established, or staged a Close, or its peer's
    /// came, or one of them went. The first step told of a link that was told up ahead of it
    /// (`SiteFacts::tell_ahead`) moved it.
    pub fn moves_link(self) -> bool {
        const LINK: u32 = READ_ESTABLISHED
            | READ_PEER_CLOSED
            | READ_AHEAD
            | (READ_CLOSE_MASK as u32) << READ_CLOSE_SHIFT;
        (self.was ^ self.now) & LINK != 0
    }

    /// Whether the step established the link's session.
    pub fn establishes(self) -> bool {
        self.now & !self.was & READ_ESTABLISHED != 0
    }

    /// Whether the link waits for a buffer that it did not wait for before the step.
    pub fn begins_buffer_wait(self) -> bool {
        const WAIT: u32 = READ_WAITS_FOR_BUFFER | READ_BUFFER_BACK;
        self.was & WAIT != READ_WAITS_FOR_BUFFER && self.now & WAIT == READ_WAITS_FOR_BUFFER
    }
}

/// The place holds no link that hears of input sorted for it ([`SiteFacts::hear_sorted`]).
#[cfg(feature = "udp-listen")]
const SORT_UNHEARD: u32 = 0;
/// Nothing was sorted for the link since its read last began.
#[cfg(feature = "udp-listen")]
const SORT_NONE: u32 = 1;
/// Input was sorted for the link since its read last began.
#[cfg(feature = "udp-listen")]
const SORT_TOLD: u32 = 2;

/// The words a link's node is kept in ([`SiteFacts::node`]).
const NODE_WORDS: usize = ZID_MAX / 4;

// A node's bytes fill its words whole.
const _: () = assert!(NODE_WORDS * 4 == ZID_MAX);

/// The count of a link's writes a writer read as it began ([`SiteFacts::write_mark`]): what it
/// tells the facts it drained up to when it leaves nothing owed ([`SiteFacts::wrote`]).
#[cfg(wz_link_owes)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteMark(u32);

/// What a wait over the rows reads of the link placed at a face's place
/// ([`SiteFacts::placed_wait`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacedWait {
    /// No link, or none whose pump reads its input.
    None,
    /// A link that waits in its own loop, or names a handle a wait has no word for.
    OwnLoop,
    /// A link whose input is waited on by this.
    On(WaitOn),
}

/// What a read's wait reads of a row in one look at its words ([`SiteFacts::look_row`]).
#[cfg(any(feature = "listen", feature = "group"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowLook {
    /// Whether the row's link is established ([`ReadFacts::established`]).
    pub established: bool,
    /// Whether the row's link holds input its next step reads at once, so there is no wait
    /// ([`FaceEntry::Holds`]).
    pub holds: bool,
    /// How often the row told what its link waits on, where that alone is its entry: the link is
    /// waited on for its input or the row gives none, and neither its room, another's buffer nor a
    /// timer of its stack is read for it. `None` where the entry is to be read ([`row_wait`]).
    pub told: Option<u32>,
}

/// The wait's word of a link that waits in its own loop: the kind of the three top bits that no
/// handle packs to (`WaitOn::packed`).
const WAIT_OWN_LOOP: u64 = !(u64::MAX >> 3);

/// The facts of a face's link that a view of the face's place ([`SiteWire`]) reads with no lend
/// of the place, since a send may hold the place while it waits for its link's room. Each has its
/// own rule of who writes it, so no write is lost to another:
///
/// - the read's word ([`ReadFacts`]): written whole, after each step of the link's receive, by
///   the holder of the face's read alone, who also clears the facts as the place is given a link
///   or emptied of one ([`FaceSite::hold`], [`FaceSite::take`]) and forgets them as it lets the
///   link go ([`FaceSite::empty_or_next`], [`SiteFacts::forget_link`]). A holder of the place
///   that makes a let go left to it writes none of the read's facts: on another thread it would
///   write them beside the read's own tells;
/// - whether the link owes its stack a write: two counts, as a producer's and a consumer's. Whoever
///   leaves bytes owed on the link (a send under the place, or the read's step outside it) moves
///   `written` on, and whoever leaves nothing owed sets `drained` to the count of `written` it
///   read before it wrote (`Self::write_mark`, `Self::wrote`). The link owes a write while
///   the two differ. A writer that finds the link's send half held by the other tells nothing,
///   that one telling as it lets go (`Self::read_wrote`, [`FaceSite::tell_written`]);
/// - whether another link's read took input of this one off the socket the two share, since this
///   link's read last began: told by whoever took it (`Self::tell_sorted`), from any thread and
///   at any time while the place holds the link, and taken by the holder of the face's read as it
///   begins a step (`Self::take_sorted`). Not a bit of the read's word, which that holder writes
///   whole: a step that ends as the input is sorted would write over it;
/// - the node the link reached: told once per link by the read ([`Self::tell_node`]), and read
///   whole or not at all, as a sequence count guards its words across the change of the place's
///   link;
/// - what a wait on the link's input names: told once per link by the holder of the face's read
///   as it places the link ([`Self::tell_wait`]), cleared with the rest, and read whole or not at
///   all by a count of its own, as the node is.
///
/// Laid out as declared (`repr(C)`), the words each step reads or writes last (`peer_row`, "Lines").
#[repr(C)]
pub struct SiteFacts {
    /// Even while the node's words are whole, odd while the read writes them.
    node_seq: AtomicU32,
    /// The node's length, 0 for none.
    node_len: AtomicU32,
    /// The node's bytes, zero past its length.
    node_bytes: [AtomicU32; NODE_WORDS],
    /// Even while the wait's words are whole, odd while the holder of the read writes them.
    wait_seq: AtomicU32,
    /// What a wait on the link's input names, packed (`WaitOn::packed`) and cut in two, low word
    /// first, both 0 for none: told as the link is placed and cleared as it goes, so a wait over
    /// the rows reads it off the row and not off the session's record of the link.
    wait_words: [AtomicU32; 2],
    /// How long, in milliseconds, a message that may not be dropped waits for room on the link,
    /// where one is stated for it, told as it is established: 0 for the session's.
    #[cfg(feature = "link-times")]
    send_wait_ms: AtomicU32,
    /// How long, in microseconds, a message that may not be dropped waits on the link with
    /// nothing of it going out, where one is stated for it, told as it is established: 0 for the
    /// session's.
    #[cfg(feature = "link-times")]
    no_progress_us: AtomicU32,
    /// Whether this node dialled the link, told with its node.
    #[cfg(feature = "listen")]
    dialled: crate::atomic::AtomicBool,
    /// Whether the link ran the multilink extension with its node, told as it is established.
    #[cfg(all(feature = "listen", feature = "transport-multilink"))]
    joins: crate::atomic::AtomicBool,
    /// The crossing stated for the link, told with its node: 0 for none, else one more than the
    /// value's index among [`CrossingLinks`]'s.
    #[cfg(all(feature = "listen", feature = "link-settings"))]
    crossing: crate::atomic::AtomicU8,
    /// Whether the link was told its end by the session ([`FaceSession::told_end`]), one of
    /// [`NOT_TOLD`], [`TOLD`] and [`TELL_LEFT`]: told and read under the session's lock, where the
    /// link's place may be another thread's, and left by a holder of that place.
    #[cfg(feature = "listen")]
    told_end: crate::atomic::AtomicU8,
    /// Whether what the link's read owes waits for the end of a chain the link keeps
    /// ([`FaceSite::stands_behind_chain`]): written under the face's place, read by the read.
    #[cfg(any(feature = "listen", feature = "std"))]
    behind_chain: crate::atomic::AtomicBool,
    /// Whether the stack under the link placed may name a time to be stepped at, which moves with no
    /// tell ([`Self::keeps_timer`]): written with the wait's words, by their teller.
    #[cfg(wz_link_steps)]
    timed: crate::atomic::AtomicBool,
    /// Whether a teller is in (`Self::one_teller`): a debug build's check of the read's rule.
    #[cfg(debug_assertions)]
    telling: crate::atomic::AtomicBool,
    /// Whether input of the link waits that the read's word does not tell of: [`SORT_UNHEARD`],
    /// [`SORT_NONE`] or [`SORT_TOLD`].
    #[cfg(feature = "udp-listen")]
    sorted: AtomicU32,
    /// The count of `written` the last writer that left nothing owed read as it began.
    #[cfg(wz_link_owes)]
    drained: AtomicU32,
    /// How many writes left bytes owed on the link.
    #[cfg(wz_link_owes)]
    written: AtomicU32,
    /// The read's word ([`ReadFacts::word`]).
    read: AtomicU32,
}

impl SiteFacts {
    /// The facts of no link: not established, holding nothing, owing nothing, naming no node.
    fn new() -> Self {
        Self {
            read: AtomicU32::new(0),
            #[cfg(wz_link_owes)]
            written: AtomicU32::new(0),
            #[cfg(wz_link_owes)]
            drained: AtomicU32::new(0),
            #[cfg(feature = "udp-listen")]
            sorted: AtomicU32::new(SORT_UNHEARD),
            node_seq: AtomicU32::new(0),
            node_len: AtomicU32::new(0),
            node_bytes: core::array::from_fn(|_| AtomicU32::new(0)),
            #[cfg(feature = "listen")]
            dialled: crate::atomic::AtomicBool::new(false),
            #[cfg(all(feature = "listen", feature = "transport-multilink"))]
            joins: crate::atomic::AtomicBool::new(false),
            #[cfg(all(feature = "listen", feature = "link-settings"))]
            crossing: crate::atomic::AtomicU8::new(0),
            #[cfg(feature = "listen")]
            told_end: crate::atomic::AtomicU8::new(NOT_TOLD),
            #[cfg(any(feature = "listen", feature = "std"))]
            behind_chain: crate::atomic::AtomicBool::new(false),
            #[cfg(feature = "link-times")]
            send_wait_ms: AtomicU32::new(0),
            #[cfg(feature = "link-times")]
            no_progress_us: AtomicU32::new(0),
            wait_seq: AtomicU32::new(0),
            wait_words: [AtomicU32::new(0), AtomicU32::new(0)],
            #[cfg(wz_link_steps)]
            timed: crate::atomic::AtomicBool::new(false),
            #[cfg(debug_assertions)]
            telling: crate::atomic::AtomicBool::new(false),
        }
    }

    /// What the face's read last told of the link, with the input another link's read took off a
    /// socket the two share since (`Self::tell_sorted`) as input it holds.
    #[inline(always)]
    pub fn read(&self) -> ReadFacts {
        let facts = ReadFacts::of_word(self.read.load(Ordering::Acquire));
        #[cfg(feature = "udp-listen")]
        let facts = ReadFacts {
            holds_input: facts.holds_input || self.sorted.load(Ordering::Acquire) == SORT_TOLD,
            ..facts
        };
        facts
    }

    /// The place holds a link that is told of input another link's read takes
    /// ([`Self::tell_sorted`]): by the holder of the face's read, as it places the link.
    #[cfg(feature = "udp-listen")]
    pub fn hear_sorted(&self) {
        let _one = self.one_teller();
        self.sorted.store(SORT_NONE, Ordering::Release);
    }

    /// Tell that input of the link waits which another link's read took off the socket the two
    /// share, before the link's reader is woken for it: by the thread of that read. Nothing where
    /// the place holds no link that hears it, so a tell that comes after its link went leaves no
    /// input to read of none.
    #[cfg(feature = "udp-listen")]
    pub fn tell_sorted(&self) {
        let _ =
            self.sorted
                .compare_exchange(SORT_NONE, SORT_TOLD, Ordering::AcqRel, Ordering::Relaxed);
    }

    /// Take what was told of input sorted for the link ([`Self::tell_sorted`]): by the holder of
    /// the face's read before a step that reads the link, which then reads all that was sorted
    /// before this and tells what it left ([`Self::tell`]); what is sorted from here on is told
    /// anew.
    #[cfg(feature = "udp-listen")]
    #[inline]
    pub fn take_sorted(&self) {
        if self.sorted.load(Ordering::Relaxed) == SORT_TOLD {
            core::hint::cold_path();
            let _ = self.sorted.compare_exchange(
                SORT_TOLD,
                SORT_NONE,
                Ordering::AcqRel,
                Ordering::Relaxed,
            );
        }
    }

    /// Tell `facts` of the link: by the holder of the face's read alone, after a step of the
    /// link's receive.
    #[inline]
    pub fn tell(&self, facts: ReadFacts) {
        let _one = self.one_teller();
        self.read.store(facts.word(), Ordering::Release);
    }

    /// What telling `facts` changes in what the read last told ([`Self::tell_step`]).
    #[inline(always)]
    pub fn step(&self, facts: ReadFacts) -> ReadTurn {
        ReadTurn {
            was: self.read.load(Ordering::Acquire),
            now: facts.word(),
        }
    }

    /// Whether the read last told [`ReadFacts::STANDING`]: a step that leaves the link so again has
    /// nothing to tell.
    #[inline(always)]
    pub fn tells_standing(&self) -> bool {
        self.read.load(Ordering::Acquire) == READ_ESTABLISHED
    }

    /// Tell the facts of the turn `step` ([`Self::step`]), as [`Self::tell`] tells them: a turn
    /// that changes nothing writes nothing. A buffer given back since the turn was read
    /// ([`Self::buffer_back`]) stays marked then, on the word whose wait it answers.
    #[inline(always)]
    pub fn tell_step(&self, step: ReadTurn) {
        if step.is_change() {
            let _one = self.one_teller();
            self.read.store(step.now, Ordering::Release);
        }
    }

    /// Tell the link established before the step that establishes it: by the holder of the face's
    /// read, which holds the place the link's sends are made under until that step was made, in the
    /// hold of the session that brings the face up. So whoever finds the face up finds its link
    /// standing, and a send to it goes behind the step's. What the step came to is what the read
    /// tells next, a move of the link either way.
    #[cfg(feature = "listen")]
    pub fn tell_ahead(&self) {
        let _one = self.one_teller();
        self.read
            .fetch_or(READ_ESTABLISHED | READ_AHEAD, Ordering::AcqRel);
    }

    /// The link is told its end ([`FaceSession::told_end`]) and its peer nothing: the peer left it for
    /// another it opened from the same address, where a Close of this one would be read as that
    /// one's. Under the session's lock, as [`FaceSession::tell_end`].
    #[cfg(all(feature = "listen", feature = "udp-listen"))]
    pub fn tell_left(&self) {
        self.told_end.store(TOLD, Ordering::Relaxed);
    }

    /// A receive buffer came back, given by another face's read or found by this one's after it
    /// told its link waits for one: where the word the read told waits for a buffer, it says the
    /// link's input is read at once from now on, until the read tells anew. Whether it was marked.
    /// The one write of the word by a hand other than its read's, and the one that cannot be lost
    /// to it: a read that told its wait after a giver looked finds the buffer itself, as it looks
    /// again once its word is told.
    pub fn buffer_back(&self) -> bool {
        let mut now = self.read.load(Ordering::Acquire);
        loop {
            if now & READ_WAITS_FOR_BUFFER == 0 || now & READ_BUFFER_BACK != 0 {
                return false;
            }
            match self.read.compare_exchange_weak(
                now,
                now | READ_BUFFER_BACK,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(seen) => now = seen,
            }
        }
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

    /// What a wait on the link's input names, as the holder of the face's read told it as the
    /// link was placed ([`Self::tell_wait`]); `None` for a link that waits in its own loop, for
    /// none, and while the words are written ([`Self::placed_wait`]).
    pub fn wait(&self) -> Option<WaitOn> {
        match self.placed_wait() {
            PlacedWait::On(on) => Some(on),
            PlacedWait::None | PlacedWait::OwnLoop => None,
        }
    }

    /// What a wait over the rows reads of the link placed here ([`Self::tell_wait`]): none, or
    /// none whose pump reads it; one that waits in its own loop; or what its input is waited on
    /// by. Words read while they are written are read as a link in its own loop, which the wait
    /// looks at again: the placing that writes them is under way.
    pub fn placed_wait(&self) -> PlacedWait {
        let seq = self.wait_seq.load(Ordering::Acquire);
        if seq & 1 != 0 {
            return PlacedWait::OwnLoop;
        }
        let [low, high] = &self.wait_words;
        let word = u64::from(low.load(Ordering::Relaxed))
            | (u64::from(high.load(Ordering::Relaxed)) << 32);
        // As in `Self::node`: the words read before the second read of the count.
        fence(Ordering::Acquire);
        if self.wait_seq.load(Ordering::Relaxed) != seq {
            return PlacedWait::OwnLoop;
        }
        match word {
            0 => PlacedWait::None,
            word => WaitOn::unpacked(word).map_or(PlacedWait::OwnLoop, PlacedWait::On),
        }
    }

    /// What a read's wait reads of the row first: with the same count told twice, the row's
    /// entry ([`row_wait`]) is the same. The count is read before the read's word and the writes, as
    /// `row_wait` reads what the count guards before them.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    pub fn look_row(&self) -> RowLook {
        let told = self.wait_seq.load(Ordering::Acquire);
        let word = self.read.load(Ordering::Acquire);
        let plain = self.rests_at(word);
        let plain = plain && told & 1 == 0 && !self.keeps_timer();
        RowLook {
            established: word & READ_ESTABLISHED != 0,
            holds: !plain && self.holds_unread(),
            told: plain.then_some(told),
        }
    }

    /// Whether the row's link holds input its next step reads at once: none waited on for its input
    /// alone does, and none with no link named.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    pub fn holds_unread(&self) -> bool {
        self.read().holds_input && self.placed_wait() != PlacedWait::None
    }

    /// Whether the row, turned by the holder of the face's read with no look at its link's life,
    /// leaves its link as [`ReadFacts::STANDING`] says and waited on for its input alone, as
    /// [`Self::look_row`] reads it. What the wait names is told by that holder alone, as it places
    /// a link or lets one go, so the entry the row had before the turn is its entry still.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    pub fn stands_at_rest(&self) -> bool {
        self.tells_standing() && self.rests_at(READ_ESTABLISHED) && !self.keeps_timer()
    }

    /// Whether the stack under the link placed may name a time to be stepped at
    /// (`SessionDatagramLink::step_due_ms`), so its entry is asked for at each wait and the row never
    /// rests: a link placed is taken for one until its placer says it keeps none
    /// ([`Self::tell_untimed`]), and a row with no link keeps none.
    #[inline(always)]
    pub fn keeps_timer(&self) -> bool {
        #[cfg(wz_link_steps)]
        {
            self.timed.load(Ordering::Relaxed)
        }
        #[cfg(not(wz_link_steps))]
        {
            false
        }
    }

    /// Tell that the stack under the link placed keeps no timer
    /// (`SessionDatagramLink::keeps_timer`), by the holder of the face's read once it told the
    /// link's wait ([`Self::tell_wait`]).
    pub fn tell_untimed(&self) {
        let _one = self.one_teller();
        #[cfg(wz_link_steps)]
        self.timed.store(false, Ordering::Relaxed);
    }

    /// Whether the link is waited on for its input alone, the read's word being `word`: nothing
    /// held, stopped or waited for beside it, no input sorted for it and no write owed.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn rests_at(&self, word: u32) -> bool {
        let rests = word & READ_UNREST == 0;
        #[cfg(feature = "udp-listen")]
        let rests = rests && self.sorted.load(Ordering::Acquire) != SORT_TOLD;
        #[cfg(wz_link_owes)]
        let rests = rests && !self.owes_write();
        rests
    }

    /// What a walk reads of the row at `at` in the face table while its face rests: no entry, and
    /// the count it had told, which stays in what the rows told ([`FacesNamed`]), or a face that
    /// comes to rest would take from the sum what another row adds.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    pub fn at_rest(&self, at: usize) -> EntryRead {
        let told = self.wait_seq.load(Ordering::Acquire);
        EntryRead {
            at,
            told: (told & 1 == 0).then_some(told),
            entry: None,
        }
    }

    /// The row's entry as `entry` reads it, at `at` in the face table, with the count the row had
    /// told before: the same count told later says the same entry, as `Self::look_row` reads it. The
    /// count is read first, so a link told anew while the entry is read leaves another count.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn read_counted(&self, at: usize, entry: impl FnOnce() -> Option<FaceEntry>) -> EntryRead {
        let told = self.wait_seq.load(Ordering::Acquire);
        let entry = entry();
        let plain = match &entry {
            None => true,
            // Its input alone is named too where it waits for the holder of the face's place, and its
            // next turn is owed whatever a wait finds.
            Some(FaceEntry::Wait { on, .. }) => {
                on.input
                    && !on.room
                    && self.read.load(Ordering::Acquire) & READ_WAITS_FOR_PLACE == 0
            }
            Some(_) => false,
        };
        let plain = plain && !self.keeps_timer();
        EntryRead {
            at,
            told: plain.then_some(told),
            entry,
        }
    }

    /// Tell what a wait on the input of the link placed now names, by the holder of the face's
    /// read as it places the link: `None` for a link that waits in its own loop, as is a handle
    /// the word has no room for, which a read looks at again rather than waits on.
    pub fn tell_wait(&self, on: Option<WaitOn>) {
        let _one = self.one_teller();
        self.write_wait(on.and_then(WaitOn::packed).unwrap_or(WAIT_OWN_LOOP));
    }

    /// Tell that no wait names the link's input from here on, by the holder of the face's read as
    /// the link's pump goes before its wire: nothing reads that input, so the link holds none for a
    /// read to take, and a wait over the rows passes the row over.
    pub fn end_wait(&self) {
        let _one = self.one_teller();
        self.read.fetch_and(!READ_HOLDS_INPUT, Ordering::Release);
        #[cfg(feature = "udp-listen")]
        self.sorted.store(SORT_UNHEARD, Ordering::Release);
        self.write_wait(0);
    }

    /// Write the wait's word `word` inside an odd count, as `Self::write_node` writes the node.
    fn write_wait(&self, word: u64) {
        let seq = self.wait_seq.load(Ordering::Relaxed);
        self.wait_seq.store(seq.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        let [low, high] = &self.wait_words;
        low.store(word as u32, Ordering::Relaxed);
        high.store((word >> 32) as u32, Ordering::Relaxed);
        #[cfg(wz_link_steps)]
        self.timed.store(word != 0, Ordering::Relaxed);
        self.wait_seq.store(seq.wrapping_add(2), Ordering::Release);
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
        // Named anew, as a tell made while the place's last link went may stand yet.
        #[cfg(feature = "listen")]
        self.told_end.store(NOT_TOLD, Ordering::Relaxed);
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

    /// Tell the crossing stated for the link, `None` for the session's: by the holder of the
    /// face's read alone, with the link's node, before it tells the link established
    /// ([`Self::tell`]), whose word a judge of a second link to the node reads first
    /// (`LinkSupervisor::read_node`).
    #[cfg(all(feature = "listen", feature = "link-settings"))]
    pub fn tell_crossing(&self, crossing: Option<CrossingLinks>) {
        let _one = self.one_teller();
        let code = match crossing.map(PolicyValue::in_build) {
            None => 0,
            Some(CrossingLinks::TieByZid) => 1,
            Some(CrossingLinks::KeepEach) => 2,
        };
        self.crossing.store(code, Ordering::Relaxed);
    }

    /// The crossing stated for the link, as told ([`Self::tell_crossing`]); `None` before, and
    /// for the session's.
    #[cfg(all(feature = "listen", feature = "link-settings"))]
    pub fn crossing(&self) -> Option<CrossingLinks> {
        match self.crossing.load(Ordering::Relaxed) {
            1 => Some(CrossingLinks::TieByZid),
            2 => Some(CrossingLinks::KeepEach),
            _ => None,
        }
    }

    /// Whether what the link's read owes waits for the end of a chain the link keeps
    /// ([`FaceSite::stands_behind_chain`]).
    #[inline(always)]
    pub fn behind_chain(&self) -> bool {
        #[cfg(any(feature = "listen", feature = "std"))]
        {
            self.behind_chain.load(Ordering::Relaxed)
        }
        #[cfg(not(any(feature = "listen", feature = "std")))]
        {
            false
        }
    }

    /// Say whether [`Self::behind_chain`]: under the face's place, or as the link goes.
    #[inline(always)]
    fn set_behind_chain(&self, behind: bool) {
        #[cfg(any(feature = "listen", feature = "std"))]
        self.behind_chain.store(behind, Ordering::Relaxed);
        #[cfg(not(any(feature = "listen", feature = "std")))]
        let _ = behind;
    }

    /// Tell how long, in milliseconds, a message that may not be dropped waits for room on the
    /// link, `None` for the session's: by the holder of the face's read alone, before it tells the
    /// link established ([`Self::tell`]), whose word a sender to the link reads first. A wait past
    /// the fact's width is told as the longest it holds.
    #[cfg(feature = "link-times")]
    pub fn tell_send_wait(&self, wait_ms: Option<u64>) {
        let _one = self.one_teller();
        let wait_ms = wait_ms.map_or(0, |wait_ms| u32::try_from(wait_ms).unwrap_or(u32::MAX));
        self.send_wait_ms.store(wait_ms, Ordering::Relaxed);
    }

    /// How long, in milliseconds, a message that may not be dropped waits for room on the link,
    /// as told ([`Self::tell_send_wait`]); `None` before, and for the session's.
    #[cfg(feature = "link-times")]
    pub fn send_wait_ms(&self) -> Option<u64> {
        match self.send_wait_ms.load(Ordering::Relaxed) {
            0 => None,
            wait_ms => Some(u64::from(wait_ms)),
        }
    }

    /// Tell how long, in microseconds, a message that may not be dropped waits on the link with
    /// nothing of it going out, `None` for the session's: as [`Self::tell_send_wait`] tells the
    /// wait, a window past the fact's width told as the longest it holds.
    #[cfg(feature = "link-times")]
    pub fn tell_no_progress(&self, window_us: Option<u64>) {
        let _one = self.one_teller();
        let window_us =
            window_us.map_or(0, |window_us| u32::try_from(window_us).unwrap_or(u32::MAX));
        self.no_progress_us.store(window_us, Ordering::Relaxed);
    }

    /// How long, in microseconds, a message that may not be dropped waits on the link with
    /// nothing of it going out, as told ([`Self::tell_no_progress`]); `None` before, and for the
    /// session's.
    #[cfg(feature = "link-times")]
    pub fn no_progress_us(&self) -> Option<u64> {
        match self.no_progress_us.load(Ordering::Relaxed) {
            0 => None,
            window_us => Some(u64::from(window_us)),
        }
    }

    /// The count of the link's writes as a writer begins ([`Self::wrote`]).
    #[inline]
    #[cfg(wz_link_owes)]
    pub fn write_mark(&self) -> WriteMark {
        WriteMark(self.written.load(Ordering::Acquire))
    }

    /// What a write begun at `mark` left: the link owes its stack a write (`owes`), counted as
    /// one more write left owed, or it owes nothing, and every write counted up to `mark` was
    /// drained. A write counted after `mark` stays owed, whichever of the two writers is last.
    /// Whether the link begins to owe with it: a write left owed on a link that owed none.
    #[inline]
    #[cfg(wz_link_owes)]
    pub fn wrote(&self, mark: WriteMark, owes: bool) -> bool {
        if owes {
            let before = self.written.fetch_add(1, Ordering::AcqRel);
            before == self.drained.load(Ordering::Acquire)
        } else {
            debug_assert!(
                self.written.load(Ordering::Relaxed).wrapping_sub(mark.0) <= u32::MAX / 2,
                "a write's mark is a count its own site's writes reached"
            );
            self.drained.store(mark.0, Ordering::Release);
            false
        }
    }

    /// What the read's step of `link`, begun at `mark`, left owed on it ([`Self::wrote`]), as the
    /// link answers with its send half free ([`SessionDatagramLink::owes_write_if_free`]), and
    /// whether it was. While a send holds that half nothing is told: the send holds the face's
    /// place and tells what it left as it lets go, draining to the mark it took as it began. A
    /// write counted here for it would come after that mark, and the face would look owing after
    /// the send wrote every byte: its read would then wait for room it has and step a link that
    /// brought nothing.
    #[inline]
    #[cfg(wz_link_owes)]
    pub fn read_wrote<L: ?Sized + SessionDatagramLink>(&self, mark: WriteMark, link: &L) -> bool {
        let Some(owes) = link.owes_write_if_free() else {
            return false;
        };
        self.wrote(mark, owes);
        true
    }

    /// Whether the link owes its stack the rest of what it was handed: a write left owed that no
    /// writer drained since.
    #[inline]
    #[cfg(wz_link_owes)]
    pub fn owes_write(&self) -> bool {
        self.drained.load(Ordering::Acquire) != self.written.load(Ordering::Acquire)
    }

    /// Whether every write counted by `mark` was drained since ([`Self::write_mark`]). The writes of a
    /// place given another link were all drained as the one before went.
    #[inline]
    #[cfg(wz_link_owes)]
    pub fn drained_to(&self, mark: WriteMark) -> bool {
        self.drained.load(Ordering::Acquire).wrapping_sub(mark.0) <= u32::MAX / 2
    }

    /// The facts of no link, as the place is given a link or emptied of one under a hold the
    /// holder of the face's read took: the read's, and the write counts.
    fn clear(&self) {
        self.forget_link();
        #[cfg(wz_link_owes)]
        self.forget_writes();
    }

    /// The read's facts of no link, by the holder of the face's read as it lets the link go,
    /// whichever holder of the place lets the parts go.
    // Out of line: each place given a link or emptied of one inlined the node's write.
    #[inline(never)]
    pub fn forget_link(&self) {
        let _one = self.one_teller();
        self.read.store(0, Ordering::Release);
        #[cfg(feature = "udp-listen")]
        self.sorted.store(SORT_UNHEARD, Ordering::Release);
        if self.has_node() {
            self.write_node(&[]);
        }
        if self.placed_wait() != PlacedWait::None {
            self.write_wait(0);
        }
        #[cfg(feature = "listen")]
        self.told_end.store(NOT_TOLD, Ordering::Relaxed);
        #[cfg(feature = "listen")]
        self.dialled.store(false, Ordering::Relaxed);
        #[cfg(all(feature = "listen", feature = "transport-multilink"))]
        self.joins.store(false, Ordering::Relaxed);
        #[cfg(all(feature = "listen", feature = "link-settings"))]
        self.crossing.store(0, Ordering::Relaxed);
        self.set_behind_chain(false);
        #[cfg(feature = "link-times")]
        self.send_wait_ms.store(0, Ordering::Relaxed);
        #[cfg(feature = "link-times")]
        self.no_progress_us.store(0, Ordering::Relaxed);
    }

    /// No write owed, as the parts go: by whichever holder of the place lets them go, as every
    /// holder that writes the link tells what it left ([`Self::wrote`]).
    #[cfg(wz_link_owes)]
    fn forget_writes(&self) {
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
/// is up or in its handshake (`Link::Placed`): a handle on that row, the wait on its room, read
/// off the link once, as it is placed, and what it counts (`resource-snapshot`,
/// `link-loss-count`). The link's parts and its end lie in the row, apart from the session's
/// state, and are read through the handle ([`Self::wire`]). The wait on its input is told to the
/// row's facts as it is placed ([`SiteFacts::tell_wait`]), where a wait over the rows reads it
/// with nothing of the session held.
// One handle on the row, not the row found by its place at each read: a read by place carries the
// rows' handle, the place and the row's lookup into every read of a link, which measured above
// the one load of a handle in every build (e2d 8.2).
pub struct PlacedLink<R: SiteRow> {
    row: core::ptr::NonNull<R>,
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
        row.site().facts().tell_wait(input);
        Self {
            row: core::ptr::NonNull::from(row),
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
}

/// `f` on the link placed from `row` when its place is free now, by a try of the place that
/// waits for nothing ([`FaceSite::try_hold_send`]), what the hold left owed on the link told to
/// the place's facts as it lets go: what `f` answered, or [`Lend::Held`] while another holder
/// has the place and [`Lend::Empty`] while it holds no link. The try and its let go are each one
/// body for every act of a view and every lend of the link's session.
#[inline(always)]
fn on_row_link<R: SiteRow, U>(row: &R, f: impl FnOnce(LentLink<'_, SessionOf<R>>) -> U) -> Lend<U> {
    match row.site().try_hold_send() {
        Lend::Lent(send) => send.link().map_or(Lend::Empty, |link| Lend::Lent(f(link))),
        Lend::Held => Lend::Held,
        Lend::Empty => Lend::Empty,
    }
}

/// Which face the link of a row stood joined to as a holder read it ([`SiteRow::face_site`]).
struct JoinRead<'a, R: SiteRow> {
    row: &'a R,
    face: Option<&'a FaceSite<R::Kind, R::Parts>>,
}

impl<R: SiteRow> JoinRead<'_, R> {
    /// Whether the row's link stands as it was read. A link joins a face with its row's place and
    /// that face's held, so what a holder of the row's place reads here stands while it holds it.
    #[inline(always)]
    fn stands(&self) -> bool {
        match (self.face, self.row.face_site()) {
            (None, None) => true,
            (Some(read), Some(now)) => core::ptr::eq(read, now),
            _ => false,
        }
    }
}

/// The hold of the place of the face the link of a row joined; `None` where it joined none.
type JoinedFace<'a, R> = Option<SitePlacing<'a, <R as SiteRow>::Kind, <R as SiteRow>::Parts>>;

/// `own`, which takes the place of `row`'s link, made after the place of the face the link joined
/// is held, where it joined one ([`SiteRow::face_site`]): the one place the order of the two is
/// written, the face's first. The face's is waited for where `waits`, else tried:
/// [`Lend::Held`] while another holder has it. `own` answers `None` where it holds the row's place
/// and the link joined a face, or another, since the join was read ([`JoinRead::stands`]): both
/// are then taken again. The face's hold is the caller's to let go of after what `own` took.
#[inline(always)]
fn after_face<'a, R: SiteRow, U>(
    row: &'a R,
    waits: bool,
    mut own: impl FnMut(&JoinRead<'a, R>) -> Option<U>,
) -> Lend<(U, JoinedFace<'a, R>)> {
    loop {
        let read = JoinRead {
            row,
            face: row.face_site(),
        };
        let face = match read.face {
            None => None,
            Some(face) if waits => Some(face.hold_for_placing()),
            Some(face) => match face.try_hold_for_placing() {
                None => return Lend::Held,
                held => held,
            },
        };
        if let Some(taken) = own(&read) {
            return Lend::Lent((taken, face));
        }
    }
}

/// The send place of a row's link held to write on the link ([`hold_written`]), with that of the
/// face the link joined where it joined one.
pub struct WrittenLink<'a, K: LockKind, P: WireParts> {
    // Before the face's, so let go of before it.
    send: SiteSend<'a, K, P>,
    face: Option<SitePlacing<'a, K, P>>,
}

impl<'a, K: LockKind, P: WireParts> WrittenLink<'a, K, P> {
    /// The link the held parts hold, while they hold one.
    #[inline(always)]
    pub fn link(&self) -> Option<LentLink<'_, P::Session>> {
        self.send.link()
    }

    /// [`SiteSend::write_left`].
    #[cfg(feature = "app-link")]
    #[inline(always)]
    pub fn write_left(&self) {
        self.send.write_left();
    }

    /// The hold of the row's place alone, of a link that joined no face; `None`, both let go of,
    /// for one that did, whose writers all hold that face's place first.
    #[inline(always)]
    pub fn alone(self) -> Option<SiteSend<'a, K, P>> {
        self.face.is_none().then_some(self.send)
    }
}

impl<K: LockKind, P: SendParts> WrittenLink<'_, K, P> {
    /// The send part of the row's place ([`SiteSend::tx`]).
    #[inline(always)]
    pub fn tx(&mut self) -> Option<&mut P::Tx> {
        self.send.tx()
    }
}

/// Hold the place of `row`'s link to write on the link: what may write on it takes the place of
/// the face the link joined before the row's own, as that face's sends write on it under the
/// face's alone. Each is waited for where `waits`, else tried: [`Lend::Held`] while another
/// holder has either, and [`Lend::Empty`] while the row's place holds no parts.
#[inline(always)]
pub fn hold_written<R: SiteRow>(row: &R, waits: bool) -> Lend<WrittenLink<'_, R::Kind, R::Parts>> {
    let taken = after_face(row, waits, |read| {
        let send = if waits {
            row.site().hold_send().map_or(Lend::Empty, Lend::Lent)
        } else {
            row.site().try_hold_send()
        };
        read.stands().then_some(send)
    });
    match taken {
        Lend::Lent((Lend::Lent(send), face)) => Lend::Lent(WrittenLink { send, face }),
        Lend::Lent((Lend::Empty, _)) => Lend::Empty,
        Lend::Lent((Lend::Held, _)) | Lend::Held | Lend::Empty => Lend::Held,
    }
}

/// `f`, which may write on the link of `row`, on the parts its place lends ([`FaceSite::lend`]),
/// the place of the face the link joined held before it as [`hold_written`] holds the two, each
/// waited for where `waits` and tried elsewhere. [`Lend::Empty`], with `f` not run, while the row's
/// place holds no parts, and [`Lend::Held`] where another thread holds a place that was tried.
#[inline(always)]
pub fn lend_written<R: SiteRow, U>(
    row: &R,
    waits: bool,
    mut f: impl FnMut(&mut R::Parts) -> U,
) -> Lend<U> {
    if !R::JOINS {
        return row.site().lend_where(waits, f);
    }
    let lent = after_face(row, waits, |read| {
        let ran = (row.site()).lend_where(waits, |parts| read.stands().then(|| f(parts)));
        match ran {
            Lend::Lent(ran) => ran.map(Lend::Lent),
            // No parts to lend is an answer too: nothing to run `f` on.
            Lend::Empty => Some(Lend::Empty),
            Lend::Held => Some(Lend::Held),
        }
    });
    match lent {
        Lend::Lent((ran, _face)) => ran,
        Lend::Held | Lend::Empty => Lend::Held,
    }
}

/// `f`, which may write on the link placed from `row`, made on the link when its place is free now
/// ([`hold_written`], waiting for nothing).
#[inline(always)]
fn on_written_link<R: SiteRow, U>(
    row: &R,
    f: impl FnOnce(LentLink<'_, SessionOf<R>>) -> U,
) -> Lend<U> {
    if !R::JOINS {
        return on_row_link(row, f);
    }
    match hold_written(row, false) {
        Lend::Lent(held) => held.link().map_or(Lend::Empty, |link| Lend::Lent(f(link))),
        Lend::Held => Lend::Held,
        Lend::Empty => Lend::Empty,
    }
}

/// [`on_written_link`] for a read of the link beside its steps, one body for each kind of it.
#[cfg(wz_link_owes)]
#[cold]
#[inline(never)]
fn on_link_aside<R: SiteRow>(row: &R, f: &mut dyn FnMut(&LentLink<'_, SessionOf<R>>)) {
    let _ = on_written_link(row, |link| f(&link));
}

/// [`SessionDatagramLink::read_ahead`] of the link placed from `row`, and the face's read told what
/// the link then holds. Nothing is read while another holder has the place, which answers `held`.
#[cfg(wz_link_owes)]
fn look_ahead_at<R: SiteRow>(row: &R, by: ReadBy<'_>, held: Option<bool>) -> Option<bool> {
    let mut ahead = held;
    on_link_aside(row, &mut |link| {
        ahead = link.facts.fact_read_ahead(by);
        tell_held(row.site().facts(), link);
    });
    ahead
}

/// Read ahead the link placed from `row` for a wait of the thread that holds the face's read
/// ([`SessionDatagramLink::read_ahead`]), into `store` past the link's own buffer: whether the link
/// holds input now that the face's read was not told of before, which a wait of another thread's on the
/// link's stack does not find there; and whether a wait on that stack would bring it more, `None` where
/// nothing says so, its peer having left or another holder having the place.
#[cfg(wz_link_owes)]
pub fn read_row_ahead<R: SiteRow>(row: &R, store: &dyn InputStore) -> (bool, Option<bool>) {
    let facts = row.site().facts();
    let told = facts.read().holds_input;
    let ahead = look_ahead_at(row, ReadBy::Reader(store), None);
    (!told && facts.read().holds_input, ahead)
}

/// How a wait made by the one thread that reads its session's links reads them on meanwhile
/// (`LinkSupervisor::owing_waits`).
#[cfg(wz_link_owes)]
pub trait ReadsOn {
    /// The place of the link the message waits on.
    fn own(&self) -> usize;

    /// Have `read` read the link at place `at`, given the store of what the link's own buffer has no
    /// room for: what `read` answers.
    fn read(
        &self,
        at: usize,
        read: &mut dyn FnMut(&dyn InputStore) -> Option<bool>,
    ) -> Option<bool>;
}

/// Take what `store` keeps of the link placed from `row` back into the link, before a step of the
/// thread that holds the face's read ([`SessionDatagramLink::take_back`]): whether the step may read
/// the link, which it may not while another holder has the place.
#[cfg(wz_link_owes)]
pub fn take_row_back<R: SiteRow>(row: &R, store: &dyn InputStore) -> bool {
    let mut taken = false;
    on_link_aside(row, &mut |link| taken = link.facts.fact_take_back(store));
    taken
}

/// How long until the link placed from `row` is to be stepped whatever input comes
/// ([`FaceWire::step_due_ms`]), read through a try of its place: a link another thread holds
/// now is that holder's to step, and bounds no wait of this one's.
#[cfg(wz_link_steps)]
fn row_step_due_ms<R: SiteRow>(row: &R) -> Option<u64> {
    match on_row_link(row, |link| link.step_due_ms()) {
        Lend::Lent(due) => due,
        Lend::Held | Lend::Empty => None,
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

    #[cfg(feature = "link-loss-count")]
    fn count_lost(&self) -> bool {
        self.count.as_ref().map(MessageCount::count_lost).is_some()
    }

    #[cfg(feature = "link-loss-count")]
    fn take_never_left(&self) -> wz_session_core::link::NeverLeft {
        (self.count.as_ref()).map_or_else(Default::default, MessageCount::take_never_left)
    }

    /// Read through the count the record keeps, with no lend of the place; `None` for a link
    /// placed with none.
    #[cfg(feature = "lifetime-counts")]
    fn link_totals(&self) -> Option<LinkTotals> {
        self.count.as_ref().map(MessageCount::totals)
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
    /// Whether a link of a row may join another row's face whose place is a lock of its own: only
    /// then may [`Self::face_site`] name one, and elsewhere a write asks for none.
    const JOINS: bool = false;

    /// The place the link's parts lie in.
    fn site(&self) -> &FaceSite<Self::Kind, Self::Parts>;

    /// The end the link's session is ended by: where each face's end lies in its face, what names
    /// the face whose place the view reaches.
    fn end(&self) -> Self::End;

    /// The send place of the face the row's link joined, where it is another row's and a lock of
    /// its own: that face's sends write on the joined link holding that place and not the row's,
    /// so every write on the link is made under it. `None` for a link its own place alone keeps.
    #[inline(always)]
    fn face_site(&self) -> Option<&FaceSite<Self::Kind, Self::Parts>> {
        None
    }

    /// Leave the link's close to the look that loses it, which holds the place
    /// [`Self::face_site`] names: asked where a close found that place held. Never asked of a
    /// row that names none.
    #[inline(always)]
    fn leave_close(&self) {}
}

/// How an engine reads the send place and the end of one of its peers' rows ([`PeerRow`]): what a
/// view of a placed link reads of the row it was placed from ([`SiteRow`]).
pub trait PeerSite: PeerParts + Sized {
    /// How the place is held.
    type Kind: LockKind;
    /// The parts of the link the place holds.
    type Parts: WireParts;
    /// What the link's session is ended by.
    type End: LinkEnd;
    /// Whether a link may join another row's face ([`SiteRow::JOINS`]).
    const JOINS: bool = false;

    /// The place the link's parts lie in, in `row`.
    fn site(row: &PeerRow<Self>) -> &FaceSite<Self::Kind, Self::Parts>;

    /// The end the link's session in `row` is ended by.
    fn end(row: &PeerRow<Self>) -> Self::End;

    /// The send place of the face the link in `row` joined ([`SiteRow::face_site`]).
    #[inline(always)]
    fn face_site(row: &PeerRow<Self>) -> Option<&FaceSite<Self::Kind, Self::Parts>> {
        let _ = row;
        None
    }

    /// Leave the close of the link in `row` to the look that loses it
    /// ([`SiteRow::leave_close`]).
    #[inline(always)]
    fn leave_close(row: &PeerRow<Self>) {
        let _ = row;
    }
}

/// A peer's row as a view of its link reads it, through its engine ([`PeerSite`]).
impl<K: PeerSite> SiteRow for PeerRow<K> {
    type Kind = K::Kind;
    type Parts = K::Parts;
    type End = K::End;
    const JOINS: bool = K::JOINS;

    #[inline(always)]
    fn site(&self) -> &FaceSite<K::Kind, K::Parts> {
        K::site(self)
    }

    #[inline(always)]
    fn end(&self) -> K::End {
        K::end(self)
    }

    #[inline(always)]
    fn face_site(&self) -> Option<&FaceSite<K::Kind, K::Parts>> {
        K::face_site(self)
    }

    #[inline(always)]
    fn leave_close(&self) {
        K::leave_close(self);
    }
}

/// A walk of the pump's rows reads a peer's marks off the engine's words.
impl<K: PeerParts> crate::pump_rows::RowMarks for PeerRow<K>
where
    K::Words: crate::pump_rows::RowMarks,
{
    type Word = <K::Words as crate::pump_rows::RowMarks>::Word;

    #[inline(always)]
    fn marks(&self) -> &wz_session_core::face_read::FaceMarks<Self::Word> {
        self.words.marks()
    }
}

// SAFETY: the made mark is the engine's words' (`K::Words`), found at their offset in the row
// whatever the row's bytes are, as their own mark is.
unsafe impl<K: PeerParts> crate::once_rows::MarkedRow for PeerRow<K>
where
    K::Words: crate::once_rows::MarkedRow,
{
    #[inline(always)]
    unsafe fn made_at(at: core::ptr::NonNull<Self>) -> bool {
        // SAFETY: the caller's contract, for the words that lie inside the row.
        unsafe {
            <K::Words as crate::once_rows::MarkedRow>::made_at(core::ptr::NonNull::new_unchecked(
                PeerRow::words_at(at.as_ptr()),
            ))
        }
    }

    #[inline(always)]
    unsafe fn mark_made(at: core::ptr::NonNull<Self>) {
        // SAFETY: as `made_at`.
        unsafe {
            <K::Words as crate::once_rows::MarkedRow>::mark_made(core::ptr::NonNull::new_unchecked(
                PeerRow::words_at(at.as_ptr()),
            ))
        }
    }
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

    /// `f` on the link of the parts when it may be written now (`on_written_link`); nothing while
    /// another holder has the place.
    #[inline(always)]
    fn act(&self, f: impl FnOnce(LentLink<'_, SessionOf<R>>)) {
        let _ = on_written_link(self.row(), f);
    }

    /// Make the change `bits`, the link's close or its peer told of it, or leave it to the holder
    /// of the place: the row's ([`FaceSite::leave_while`]), or, for a link that joined another
    /// row's face, that face's, whose holder reaches the face's own link alone, so the close goes
    /// whole to the look that loses the link ([`SiteRow::leave_close`]).
    #[inline(always)]
    fn close_or_leave(&self, bits: u8) {
        let row = self.row();
        let closed = after_face(row, false, |read| {
            row.site().leave_while(bits, || read.stands()).then_some(())
        });
        if matches!(closed, Lend::Held) {
            row.leave_close();
        }
    }
}

/// The session's half of a link placed from the row `R`.
type SessionOf<R> = <<R as SiteRow>::Parts as WireParts>::Session;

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

    #[cfg(all(feature = "listen", feature = "link-settings"))]
    fn crossing(&self) -> Option<CrossingLinks> {
        self.row().site().facts().crossing()
    }

    /// Told as a close ([`FaceWire::close`]): the end of an established link, left to the
    /// place's holder when another thread holds it.
    fn end(&self) {
        self.close_or_leave(NEXT_CLOSE);
    }

    #[cfg(feature = "listen")]
    fn told_end(&self) -> bool {
        self.row().site().facts().told_end.load(Ordering::Relaxed) != NOT_TOLD
    }

    /// Told as [`Self::end`] is, the place's holder telling it as it lets go where another thread
    /// has the place: no later turn tells it. Marked first, so no send is given the link from here
    /// on whoever writes its Close.
    #[cfg(feature = "listen")]
    fn tell_end(&self) {
        self.row()
            .site()
            .facts()
            .told_end
            .store(TOLD, Ordering::Relaxed);
        self.close_or_leave(NEXT_END);
    }

    #[cfg(not(feature = "listen"))]
    fn tell_end(&self) {
        self.act(|link| link.session.tell_end());
    }

    fn close_reason(&self) -> Option<CloseReason> {
        self.facts().close_reason()
    }

    fn closed_by_peer(&self) -> bool {
        self.facts().peer_closed
    }

    fn refused_answer(&self) -> bool {
        self.facts().refused_answer
    }

    fn answers_anew(&self) -> bool {
        self.facts().answers_anew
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

    fn over(&self) -> bool {
        self.row().end().over()
    }

    fn holds_input(&self) -> bool {
        self.facts().holds_input
    }

    #[cfg(wz_link_owes)]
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
        self.row().site().facts().wait()
    }

    fn room_wait(&self) -> Option<WaitOn> {
        self.placed.room
    }

    /// The establishment is read by the holder that tells the close, so a link another thread
    /// holds now is closed once it lets go, as far as it is established then.
    fn close(&self) {
        self.close_or_leave(NEXT_CLOSE);
    }

    // Nothing is written while another holder has the place, and nothing is answered failed.
    #[cfg(wz_link_owes)]
    fn write_owed_now(&self) -> Result<(), LostCause> {
        match on_written_link(self.row(), |link| link.write_owed_now()) {
            Lend::Lent(wrote) => wrote,
            Lend::Held | Lend::Empty => Ok(()),
        }
    }

    #[cfg(wz_link_owes)]
    fn read_ahead(&self, by: ReadBy<'_>) -> Option<bool> {
        look_ahead_at(self.row(), by, Some(false))
    }

    /// The establishment is read by the holder that tells it, as a close reads it.
    fn tell_close(&self) {
        self.act(|link| link.tell_close());
    }

    /// Taken through a try of the place, which waits for nothing: a link another thread holds
    /// now is [`CloseTurn::Held`], for a later turn to reach, or for its holder to close whole
    /// as it lets go. A place that holds no link has nothing to drain.
    fn close_turn(&self, now_us: u64) -> CloseTurn {
        match on_written_link(self.row(), |link| link.close_turn(now_us)) {
            Lend::Lent(turn) => turn,
            Lend::Held => CloseTurn::Held,
            Lend::Empty => CloseTurn::Ended,
        }
    }

    #[cfg(any(test, wz_closes_by_turns))]
    fn read_out_turn(&self, now_us: u64) -> CloseTurn {
        match on_written_link(self.row(), |link| link.read_out_turn(now_us)) {
            Lend::Lent(turn) => turn,
            Lend::Held => CloseTurn::Held,
            Lend::Empty => CloseTurn::Ended,
        }
    }

    // Read through a try of the place: a link another thread holds now is that holder's to step,
    // and bounds no wait of this one's.
    #[cfg(wz_link_steps)]
    fn step_due_ms(&self) -> Option<u64> {
        row_step_due_ms(self.row())
    }

    /// The three facts in one read of the word the face's read told, and of the place's counts
    /// of its writes; a place that holds no wire looks quiet.
    fn look(&self) -> WireLook {
        look_of(self.row().site().facts(), site_tells::<R>())
    }
}

/// What a read's wait reads of the link whose place's facts are `facts` ([`FaceWire::look`]):
/// one read of the word the face's read told, and of the place's counts of its writes. `tells`:
/// whether a holder of the place wakes its reader ([`FaceSite::TELLS`]), without which no reader
/// waits for one.
#[inline(always)]
fn look_of(facts: &SiteFacts, tells: bool) -> WireLook {
    let told = facts.read();
    let for_place = tells && told.waits_for_place;
    if told.holds_input {
        WireLook::HoldsInput
    } else if told.waits_for_buffer || (for_place && told.reads_stopped) {
        WireLook::WaitsForBuffer
    } else if for_place {
        WireLook::WaitsForPlace
    } else if told.reads_stopped {
        WireLook::StoppedForRoom
    } else if told.waits_for_room {
        WireLook::WaitsForRoom
    } else {
        #[cfg(wz_link_owes)]
        if facts.owes_write() {
            return WireLook::OwesWrite;
        }
        WireLook::Quiet
    }
}

/// Whether a holder of the place of a row `R` wakes the row's reader ([`FaceSite::TELLS`]): known
/// when compiled.
const fn site_tells<R: SiteRow>() -> bool {
    FaceSite::<R::Kind, R::Parts>::TELLS
}

/// What the face of the row `row`, at `at` in the face table, gives a read's wait
/// ([`put_face_entries`]), read off the row with nothing of the session's record held: none where the
/// row holds no link whose pump reads it ([`SiteFacts::placed_wait`]).
pub fn row_wait<R: SiteRow>(row: &R, at: usize) -> Option<FaceEntry> {
    row_entry(
        row,
        at,
        #[cfg(wz_link_steps)]
        || row_step_due_ms(row),
    )
}

/// [`row_wait`] of a row whose stack's timer `step_due_ms` reads: what a session whose faces'
/// places are taken under a lock of its own ([`WireParts::UNDER_SEND_LOCK`]) asks, which it takes
/// for the read. Asked only of a link the wait would name.
#[cfg(wz_link_steps)]
pub fn row_wait_by<R: SiteRow>(
    row: &R,
    at: usize,
    step_due_ms: impl FnOnce() -> Option<u64>,
) -> Option<FaceEntry> {
    row_entry(row, at, step_due_ms)
}

/// The one body of [`row_wait`] and `row_wait_by`.
#[inline(always)]
fn row_entry<R: SiteRow>(
    row: &R,
    at: usize,
    #[cfg(wz_link_steps)] step_due_ms: impl FnOnce() -> Option<u64>,
) -> Option<FaceEntry> {
    let facts = row.site().facts();
    let on = match facts.placed_wait() {
        PlacedWait::None => return None,
        PlacedWait::OwnLoop => None,
        PlacedWait::On(on) => Some(on),
    };
    let look = look_of(facts, site_tells::<R>());
    // The stack's timer is read only of a link the wait would name, whose stack may keep one.
    #[cfg(wz_link_steps)]
    let left_ms = on
        .filter(|_| facts.keeps_timer())
        .filter(|_| !matches!(look, WireLook::HoldsInput | WireLook::WaitsForBuffer))
        .and_then(|_| step_due_ms());
    Some(FaceEntry::of(
        at,
        look,
        on,
        #[cfg(wz_link_steps)]
        left_ms,
    ))
}

/// What a walk that puts the faces' entries reads of the row `row`, at `at` in the face table: its
/// entry ([`row_wait`]), and the count it was read after.
#[cfg(any(feature = "listen", feature = "group"))]
#[inline(always)]
pub fn read_row<R: SiteRow>(row: &R, at: usize) -> EntryRead {
    row.site().facts().read_counted(at, || row_wait(row, at))
}

/// [`read_row`] of a row whose stack's timer `step_due_ms` reads (`row_wait_by`).
#[cfg(all(wz_link_steps, any(feature = "listen", feature = "group")))]
#[inline(always)]
pub fn read_row_by<R: SiteRow>(
    row: &R,
    at: usize,
    step_due_ms: impl FnOnce() -> Option<u64>,
) -> EntryRead {
    row.site()
        .facts()
        .read_counted(at, || row_wait_by(row, at, step_due_ms))
}

/// A send reaches the session by a try of the place, which waits for nothing: inside a hold of
/// the place on the calling thread, the holder's own, it finds the place held.
impl<R: SiteRow> LendsSession for SiteWire<'_, R> {
    type Session = SessionOf<R>;

    fn try_session<U>(&self, f: impl FnOnce(&Self::Session) -> U) -> Lend<U> {
        on_written_link(self.row(), |link| f(link.session))
    }
}

/// What a face holds for its link: nothing, a dial under way, or the link a dial made or a port
/// gave, as its row holds it ([`PeerLocked::link`]). A dial under way lies in the row's `dial`.
pub use wz_session_core::peer_row::LinkStage as Link;

/// Reading the wire of a link while it is in its handshake or up ([`PlacedWire`]).
pub trait LinkWire {
    /// The wire of the link, as a read borrows it.
    type Wire<'w>: FaceWire
    where
        Self: 'w;

    /// The wire of the link while it is in its handshake or up.
    fn wire(&self) -> Option<Self::Wire<'_>>;
}

impl<W: PlacedWire, M> LinkWire for Link<W, M> {
    type Wire<'w>
        = W::Wire<'w>
    where
        Self: 'w;

    fn wire(&self) -> Option<W::Wire<'_>> {
        self.placed().map(PlacedWire::wire)
    }
}

/// No link in place of a dial: whether the link was one. The dial lies in its row
/// (`Dial::let_go_in`), so the link lets go of nothing; any other link is left as it is.
fn end_dialing<W, M>(link: &mut Link<W, M>) -> bool {
    let Link::Dialing = link else {
        return false;
    };
    *link = Link::Idle;
    true
}

/// The dial under way of the face of a row ([`PeerLocked::dial`]), or none.
pub type DialPlace<D> = ZeroOption<Dial<D>>;

/// The texts of the endpoints a session dials and listens on, each written once when the session
/// opens into a row of the memory it reserved then (`docs/c-abi-architecture.md`, P1 and P3):
/// a dial or a port names its endpoint by its row, and nothing copies the text after the open.
/// The dial rows are at most the build's `MAX_STATIC_CONNECT`, and the listen rows at most its
/// `MAX_ADMIN_LOCATORS`, the listening locators a node holds, which the session's plan holds each
/// count to before it lends the rows; each row at most `MAX_LOCATOR_LEN` bytes. The rows are of
/// the storage `P` of the session's own state: the rows its open lent ([`Lent`]).
pub struct EndpointTexts<P: Storage = Lent> {
    dial: EndpointRows<P>,
    listen: EndpointRows<P>,
}

/// A row of a role's endpoint texts ([`EndpointRows`]): the text, whose bytes lie in the row and
/// own nothing beside it, so a table of them is let go of with no walk over its rows. A
/// `heapless` string has a drop of its own, which visits each byte to do nothing.
pub type EndpointRow = core::mem::ManuallyDrop<LocatorText>;

const _: () = assert!(!core::mem::needs_drop::<EndpointRow>());

/// The rows of one role's endpoint texts ([`EndpointTexts`]). The two roles' tables are one type,
/// bounded by the larger of their two limits, so one body writes and reads either.
pub type EndpointRows<P = Lent> = BoundedVec<
    EndpointRow,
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

/// The endpoint a link is made on: where the config lists it, which what the config states of the
/// link is read by, and the text its row keeps of it, which its link's own config is read of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MadeOn<'e> {
    /// Where the config lists it, or that a dial named it apart. Kept where a link reads what the
    /// config states of its endpoint, and nowhere else.
    #[cfg(any(feature = "link-settings", feature = "key-wire-forms"))]
    pub at: EndpointAt,
    /// Its text, as far as its link reads it.
    pub text: &'e str,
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
}

impl<P: Storage> EndpointTexts<P> {
    /// The texts of a session whose open lent `dial` for its endpoints to dial and `listen` for
    /// those to listen on, none written yet.
    pub fn over(dial: EndpointRows<P>, listen: EndpointRows<P>) -> Self {
        Self { dial, listen }
    }

    /// Write the text of the next endpoint of `role`, in the order the session dials them or
    /// listens on them: its place, which a dial names it by (`UnicastLink::endpoint_row`) or a port
    /// by (`Accepted::Link`, with `listen`).
    #[inline]
    pub fn write(&mut self, role: EndpointRole, text: &str) -> Result<usize, EndpointTextRefused>
    where
        P: wz_session_core::bounded::SeqsGrow,
    {
        // A text past a row's room is refused before a row is taken.
        if text.len() > caps::MAX_LOCATOR_LEN {
            return Err(EndpointTextRefused::TooLong { len: text.len() });
        }
        // One copy, all or nothing, and not heapless's append of a byte at a time.
        self.write_made(role, &mut |row| {
            push_text(row, text).map_err(|_| EndpointTextRefused::TooLong { len: text.len() })
        })
    }

    /// Write the text `make` makes into the next row of `role`, where the row lies: `make` is
    /// handed the row empty, and its refusal gives the row back. Neither this frame nor its caller
    /// holds a text of a row's bytes, so a text the open makes (`row_text_into`) is made in its row.
    #[inline(never)]
    pub fn write_made(
        &mut self,
        role: EndpointRole,
        make: &mut dyn FnMut(&mut LocatorText) -> Result<(), EndpointTextRefused>,
    ) -> Result<usize, EndpointTextRefused>
    where
        P: wz_session_core::bounded::SeqsGrow,
    {
        let rows = match role {
            EndpointRole::Dial => &mut self.dial,
            EndpointRole::Listen => &mut self.listen,
        };
        let at = rows.len();
        // SAFETY: the write leaves a whole row, an empty text, and cannot unwind.
        let Some(row) = (unsafe {
            rows.push_in_place(|row| {
                row.write(EndpointRow::new(LocatorText::new()));
            })
        }) else {
            return Err(EndpointTextRefused::Full);
        };
        if let Err(why) = make(row) {
            // The row owns nothing, so it is given back with nothing to let go of.
            let _ = rows.pop();
            return Err(why);
        }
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
        rows.get(at).map_or("", |row| row.as_str())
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

    /// The locator of the endpoint to listen on at `at`, without the configuration written after
    /// it (`#...`), which may hold a key: what a log names the port by. Empty past the last.
    pub fn listen_locator(&self, at: usize) -> &str {
        locator_of(self.listen_text(at))
    }

    /// The endpoint of `role` at `row`, for a link made on it.
    #[inline]
    pub fn on(&self, role: EndpointRole, row: usize) -> MadeOn<'_> {
        MadeOn {
            #[cfg(any(feature = "link-settings", feature = "key-wire-forms"))]
            at: role.at(row),
            text: self.text(role, row),
        }
    }

    /// How many endpoints the session dials.
    pub fn dials(&self) -> usize {
        self.dial.len()
    }

    /// Whether an endpoint the session dials names `locator`, each read as a locator: its text
    /// before the configuration (`#...`), as upstream makes a locator of an endpoint
    /// (`commons/zenoh-protocol/src/core/locator.rs` @ `impl From<EndPoint> for Locator {`).
    pub fn dials_locator(&self, locator: &str) -> bool {
        let locator = locator_of(locator);
        (0..self.dials()).any(|row| locator_of(self.dial_text(row)) == locator)
    }

    /// How many endpoints the session listens on.
    pub fn listens(&self) -> usize {
        self.listen.len()
    }
}

/// The locator an endpoint's text names: the text before its configuration (`#...`).
fn locator_of(endpoint: &str) -> &str {
    endpoint
        .split_once('#')
        .map_or(endpoint, |(locator, _)| locator)
}

/// The zid of the node a dial is made for, in its sixteen-byte form.
pub type NodeZid = [u8; wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES];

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

    /// The node a dial is made for, whose zid its link's InitAck must carry: the one named apart
    /// with the endpoint, none where it names none, and `found`, the node a lookup found the
    /// session's own endpoints as, for a dial of one of them.
    pub fn dialled_for(&self, found: Option<NodeZid>) -> Option<NodeZid> {
        #[cfg(feature = "listen")]
        if self.text.is_some() {
            return self.node;
        }
        found
    }

    /// Which endpoint a refusal of the dial names: the one named apart from the session's, or
    /// else the session's own in `row`, the row its face's life dials.
    fn refused_at(&self, row: usize) -> EndpointAt {
        #[cfg(feature = "listen")]
        if self.text.is_some() {
            return EndpointAt::Named;
        }
        EndpointAt::Dial(row)
    }
}

/// A face's dial under way: what it holds of the endpoint it dials beside its face's life's row
/// ([`DialNamed`]), the network's answer still to come, the stack's own dial `D` held by value,
/// and the addresses of a named host it passes to when that one is refused once under way, or not
/// answered in its time ([`crate::dial::HostWalk`]). A dial that made its link holds what it
/// names alone, for the link's handshake, until the link is placed.
pub struct Dial<D> {
    named: DialNamed,
    begun: Begun<D>,
}

impl<D> Dial<D> {
    /// The dial `pending` of one of the session's endpoints, with no address to pass to.
    pub fn new(pending: D) -> Self {
        Self::named(DialNamed::default(), Begun::alone(pending))
    }

    /// The dial `begun` of the endpoint `named` names, with the addresses it passes to.
    pub fn named(named: DialNamed, begun: Begun<D>) -> Self {
        Self { named, begun }
    }

    /// What the dial names of the endpoint it reaches beside its face's life's row.
    pub fn name(&self) -> &DialNamed {
        &self.named
    }

    /// Let go of the dial `row` holds, where it lies, the row empty after.
    // Out of line: every place a dial is let go of (its end, a link put over it, the session's
    // end, its face's place freed) keeps a call here, and the dial's drop is this body alone.
    #[inline(never)]
    fn let_go_in(row: &mut DialPlace<D>) {
        row.clear();
    }

    /// Ask the dial whether its link is made: the link, the refusal, or `None` while it is still
    /// being made. What a session's driver reads of a dial at each move of its face
    /// ([`LinkSupervisor::read_face`]).
    pub fn answer<B, N: CountKind>(&mut self) -> DialAnswer<OpenedLink<B::Pump, N>, LinkOpenError>
    where
        B: LinkBody<N>,
        D: PendingDial<B, N>,
    {
        self.begun.pending.as_mut()?.poll()
    }

    /// Take a step of the dial over `links` (`crate::dial::step`): begun over the stack `begin` names
    /// and asked nothing, or asked where none is named. The link it made, held as `hold` holds one, the
    /// refusal, or `None` while it is under way. Each address is begun as an address of the endpoint
    /// the dial reaches: the one it names apart, or the session's own to dial in `row` of `texts`
    /// ([`Self::endpoint_text`]). `late` answers whether the address under way is out of its time.
    // One place serves every address of the step: a refused one wrote nothing in it.
    #[inline(always)]
    fn step_on<N: CountKind, L, Q: Storage, H: MadeHold<L::Body, N>>(
        &mut self,
        links: &L,
        hold: &mut H,
        row: usize,
        texts: &EndpointTexts<Q>,
        begin: Option<DialOver>,
        late: impl Fn() -> bool,
    ) -> DialAnswer<H::Made, Refusal>
    where
        L: SessionLinks<N, Dial = D>,
    {
        let (named, begun) = (&self.named, &mut self.begun);
        let peer = || dial_peer(named, row, texts);
        let stepped = hold.open(&links.link_cells(), |place| {
            let answer = crate::dial::step::<N, L>(peer, links, begun, begin, late, place);
            Ok((matches!(answer, Some(Ok(()))), answer))
        });
        match stepped {
            Ok((Some(made), _)) => Some(Ok(made)),
            Ok((None, answer)) => answer?.err().map(Err),
            Err(why) => Some(Err(Refusal::Link(why))),
        }
    }

    /// The endpoint the dial reaches: the one it names apart from the session's, or the session's
    /// own to dial in `row`, the row its face's life dials, read in `texts`.
    pub fn reaches<'a, Q: Storage>(
        &'a self,
        row: usize,
        texts: &'a EndpointTexts<Q>,
    ) -> MadeOn<'a> {
        #[cfg(feature = "listen")]
        if let Some(text) = &self.named.text {
            return MadeOn {
                #[cfg(any(feature = "link-settings", feature = "key-wire-forms"))]
                at: EndpointAt::Named,
                text,
            };
        }
        texts.on(EndpointRole::Dial, row)
    }
}

/// The endpoint a dial that holds `named` reaches, as each address of it is begun: the one it
/// names apart, which no row of the session's holds, or the session's own in `row`, read in
/// `texts`.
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

/// The answer of a face's dial: the link it made, the refusal, or `None` while it is still being
/// made.
pub type DialAnswer<M, R> = Option<Result<M, R>>;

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
pub struct FaceNews {
    /// Which face it is: the dial role's, or one taken besides.
    pub role: LinkRole,
    /// What the face's link came to since it was last read, as its life's input.
    pub input: LinkInput,
    /// Whether that input is the end of a link its peer closed with a Close, which the owner
    /// tells the life before the end (`FaceLife::closed_by_peer`).
    pub closed_by_peer: bool,
}

/// Why the handshake of a face ended ([`LinkSupervisor::end_handshake`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeEnd {
    /// This end closed the link, with this reason.
    Closed(CloseReason),
    /// It ended in the way `.0` names: with no Close of this end's, or with one whose reason says
    /// less than that (`HandshakeLoss::is_refusal`).
    Ended(HandshakeLoss),
}

/// A port the session listens on, and the row of the endpoint its links are stated for, when the
/// session states one. Its row in the list the session listens on is its place among the ports'
/// rows ([`PortRow`]), so a port that breaks leaves its row to it and a link it takes is named by
/// that row. A build without `listen` opens no port, so it holds none of them.
#[cfg(feature = "listen")]
struct Listening<T> {
    /// The port's listener; none once its open was refused, as its stack has nothing more to give
    /// it: a port listened on again then takes the room the refused one held (a row of the
    /// program's table of links), and not room beside it the open never reserved.
    listener: Option<T>,
    endpoint: Option<usize>,
    /// What the port gave the last read's wait to wait on, when the port is asked for a
    /// connection only once a wait found it ready (`LinkListener::asked_when_ready`); `None` for
    /// a port asked at every step.
    on: Option<WaitOn>,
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
    /// listened on it until it listens ([`LinkSupervisor::port_refused`]): only under
    /// `listen-in-background`, whose policy listens on a port refused after the open again; a
    /// build without it lets such a port go, as zenoh-pico's accept task ends with its socket.
    #[cfg(feature = "listen-in-background")]
    pace: Option<RetryPace>,
    /// How many links taken off the port were refused for the count its endpoint states, as the
    /// log is told of them ([`LinkSupervisor::count_full`]).
    #[cfg(feature = "link-capacity")]
    full: Doublings,
    /// Whether the port is held apart from the others while the handshakes of its listener entry
    /// are as many as the entry admits (`listen-set`, [`LinkSupervisor::hold_rows`]).
    #[cfg(feature = "listen-set")]
    held_apart: bool,
}

/// What an ask of a port does at the next step ([`Listening::ask_for`]).
#[cfg(feature = "listen")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// Nothing: no listener, the ports held, asleep, or not listening.
    Not,
    /// Its open is under way: the listener is asked how the open went.
    Open,
    /// It listens: the listener is asked for a connection.
    Port,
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

    /// Whether the port, listening, is asked for a connection now, the ports held as `held`
    /// says: not while they are held, and one asleep only once a wait gathered after its wake
    /// finds it awake. One a wait names is asked where the read's wait found it ready
    /// (`LinkSupervisor::accept_at`).
    fn asked_now(&self, held: bool) -> bool {
        !self.held_by(held) && self.listener.is_some() && !self.asleep()
    }

    /// Whether the port is held, the ports held as `held` says: with all of them, or apart from
    /// them while its listener entry is full (`listen-set`).
    fn held_by(&self, held: bool) -> bool {
        #[cfg(feature = "listen-set")]
        {
            held || self.held_apart
        }
        #[cfg(not(feature = "listen-set"))]
        {
            held
        }
    }

    /// Whether the port gives a read's wait nothing, by the states that give none
    /// ([`PortState::quiet`]): with the rest, or listening while it is held apart from them.
    #[inline(always)]
    fn is_quiet(&self, quiet: u8) -> bool {
        #[cfg(feature = "listen-set")]
        let quiet = if self.held_apart {
            quiet | PortState::quiet(true)
        } else {
            quiet
        };
        quiet.wrapping_shr(self.state.place()) & 1 != 0
    }

    /// What an ask of the port does at the next step, the ports held as `held` says.
    fn ask_for(&self, held: bool) -> Ask {
        match self.state {
            PortState::Listening if self.asked_now(held) => Ask::Port,
            PortState::UnderWay if self.listener.is_some() => Ask::Open,
            _ => Ask::Not,
        }
    }

    /// Let go of the port's listener, which gives nothing more: the port stands as `state` says.
    fn end_listener(&mut self, state: PortState) {
        self.listener = None;
        self.state = state;
        self.on = None;
        self.sleep(false);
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

/// The row of a port the configuration lists, at the port's own place in the list the session
/// listens on: no port is looked for by its row, moved up when one before it goes, or kept in a
/// second table while it has no listener. A session holds one place for each port it lists, as
/// zenoh-pico's peer holds its one listened locator (`vendor/zenoh-pico/src/net/session.c` @
/// `z_result_t _z_open_locators_peer(_z_session_rc_t *zn, _z_string_t *listen_locator,`).
#[cfg(feature = "listen")]
enum PortRow<T> {
    /// No port yet, or none any more.
    Free,
    /// The port, listening or on its way to.
    Held(Listening<T>),
    /// A port the open could not listen on, listened on again at `at_us` on the session's clock
    /// and at `pace` from then on, as zenoh binds a listener that need not hold its open back
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `self.spawn_add_listener(endpoint, retry_config).await`).
    #[cfg(feature = "listen-in-background")]
    Apart { pace: RetryPace, at_us: u64 },
}

#[cfg(feature = "listen")]
impl<T> PortRow<T> {
    /// The port the row holds.
    fn held(&self) -> Option<&Listening<T>> {
        match self {
            Self::Held(listening) => Some(listening),
            _ => None,
        }
    }

    /// The port the row holds, to change.
    fn held_mut(&mut self) -> Option<&mut Listening<T>> {
        match self {
            Self::Held(listening) => Some(listening),
            _ => None,
        }
    }
}

/// The rows a session's ports are kept in ([`LinkSupervisor::init_beside_links`]), one for each port the
/// configuration lists, at its place in the list (`PortRow`): of the storage `P` of the
/// session's own state, as its endpoints' texts are ([`EndpointTexts`]). Rows the open lent
/// ([`Lent`], [`Self::placed`]), laid out with its plan, so a port the session listens on takes
/// nothing of the allocator. `Default` is a table of no row lent.
#[cfg(feature = "listen")]
pub struct ListenRows<T, P: Storage = Lent>(BoundedVec<PortRow<T>, ENDPOINT_TEXT_ROWS, P>);

#[cfg(feature = "listen")]
impl<T, P: Storage> Default for ListenRows<T, P> {
    fn default() -> Self {
        Self(BoundedVec::default())
    }
}

/// The bytes the rows of `rows` ports, each of `row_bytes`, take in an arena, as
/// [`ListenRows::placed`] places them: what a plan that knows a row's bytes and not its type lays
/// out. `None` past the address space.
#[cfg(feature = "listen")]
pub const fn lent_port_bytes(rows: usize, row_bytes: usize) -> Option<usize> {
    Arena::stride_bytes(rows, row_bytes)
}

#[cfg(feature = "listen")]
impl<T> ListenRows<T, Lent> {
    /// The bytes of one port's row: what a plan lays out for each port.
    pub const ROW_BYTES: usize = core::mem::size_of::<PortRow<T>>();

    /// The bytes the rows of `rows` ports take in an arena ([`lent_port_bytes`] of
    /// [`Self::ROW_BYTES`]). `None` past the address space.
    pub const fn lent_bytes(rows: usize) -> Option<usize> {
        lent_port_bytes(rows, Self::ROW_BYTES)
    }

    /// The rows of `rows` ports, made in `laid` at `at`, where the session's plan laid them out
    /// as [`Self::lent_bytes`] counts them.
    pub fn placed(laid: &Laid, at: At, rows: usize) -> Self {
        Self(laid.table(at, rows))
    }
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
    /// Its open was refused after the session listened on it (`Accepted::Refused`), or its listener
    /// broke (`Accepted::Broken`), and the session has not said yet whether it listens on it again or
    /// lets go of it.
    Refused,
    /// It is listened on again at this time, in microseconds of the session's clock; its
    /// listener, refused, is asked for nothing.
    #[cfg(feature = "listen-in-background")]
    Again(u64),
}

#[cfg(feature = "listen")]
impl PortState {
    /// The state's place among the states: its bit in [`Self::quiet`].
    const fn place(&self) -> u32 {
        match self {
            PortState::Listening => 0,
            PortState::UnderWay => 1,
            PortState::Refused => 2,
            #[cfg(feature = "listen-in-background")]
            PortState::Again(_) => 3,
        }
    }

    /// The states whose ports give a read's wait nothing, the ports held as `held` says, a bit a
    /// state ([`Self::place`]): a port refused, listened on again later or not, whose listener has
    /// nothing to wait on, and one that listens while the ports are held. A port whose open is under
    /// way is waited on, held or not, as its open takes no connection.
    const fn quiet(held: bool) -> u8 {
        /// The states with no listener that stands: every place from `Refused`'s on.
        const REFUSED: u8 = u8::MAX.wrapping_shl(PortState::Refused.place());
        const HELD: u8 = REFUSED | 1u8.wrapping_shl(PortState::Listening.place());
        if held {
            HELD
        } else {
            REFUSED
        }
    }
}

/// What an ask of a port for a connection came to ([`LinkSupervisor::accept_at`]); the link of a
/// connection taken is written into the place the caller handed the ask.
#[cfg(feature = "listen")]
pub enum Accepted<M> {
    /// A connection, owned as the holder of the place it was written in owns it
    /// (`MadeHold::Made`), with the row of the endpoint its port is stated for and the port's row in
    /// the list the session listens on.
    Link(M, Option<usize>, usize),
    /// No connection waits on the port now, no wait found it ready since it last had none, the
    /// stack had nothing left to take one with, or the ports are held
    /// (`LinkSupervisor::hold_ports`).
    Idle,
    /// The port listened, and its listener is broken for good and let go of. The port is kept, asked for
    /// nothing, as one refused is, until the session says of it what it says of that. Its row in the list
    /// the session listens on.
    Broken(usize),
    /// The port's open, under way when it was kept, was refused: it never listened. It is kept,
    /// asked for nothing, until the session listens on it again
    /// (`LinkSupervisor::port_refused`) or lets go of it ([`LinkSupervisor::let_go_port`]).
    /// Its row in the list the session listens on, and why its stack refused it.
    Refused(usize, LinkOpenError),
}

/// What a send with no room on a link waits for there ([`FaceWire::room_owed`]).
#[cfg(wz_link_owes)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomOwed {
    /// The room of its stack, waited on by this: the link owes it the rest of a frame.
    On(WaitOn),
    /// Nothing: its stack took all the link owed it just now, so there is room to look at.
    Written,
    /// What no wait names: the link owes nothing, its stack gives no wait, or its stack failed its
    /// write, after which a wait for its room ends at once until the read that ends the link.
    Unnamed,
}

/// What a publish that waits for an outbound slot waits on where no other thread reads or sends
/// (`LinkSupervisor::owing_waits`), in the publishing thread's own frame, so no wait takes a buffer
/// of the heap. The wait is for room on any of them, and the write that follows looks at every link,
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
/// each place a face's row ([`PeerLocked`]), the dial role's face, of a session that dials, at the
/// first place, never taken out, and each other face at a place it keeps until it is taken out. The
/// supervisor is behaviour over this table and holds no face of its own: each of its methods that
/// reads or changes a face is handed the table.
pub trait FacePlaces<K: PeerLink<N>, N: CountKind = OneTask> {
    /// Whether the table holds faces beside the dial role's. One that does not holds that face
    /// alone; what differs by it is said by the provided methods below, each known when compiled.
    const TAKES: bool;

    /// The role the face at place `at` is read in: the dial role's where the place holds its face
    /// and at every place of a table that takes no face beside it, taken at the others. A build
    /// that opens no port reads every face in the dial role's (`LinkSupervisor::read_face`).
    #[inline(always)]
    fn role_at(&self, at: usize) -> LinkRole {
        if cfg!(feature = "listen")
            && Self::TAKES
            && self.kind(at) != Some(face_table::FaceKind::Dial)
        {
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
    /// (`LinkSupervisor::end_faces`), by turns its caller waits between with nothing held: every
    /// table of more than one face, and one face's in a build whose session is closed beside other
    /// threads (`closes-by-turns`). Elsewhere one face's link tells its peer and drains the close
    /// in its own end.
    #[inline(always)]
    fn closes_side_by_side() -> bool {
        Self::TAKES || cfg!(feature = "closes-by-turns")
    }

    /// How many places the table has, held or free.
    fn places(&self) -> usize;

    /// The kind of face place `at` holds, `None` for a free place or one past the places: what
    /// says a place is a group's, whose row holds no face.
    fn kind(&self, at: usize) -> Option<face_table::FaceKind>;

    /// The row at place `at`, while it holds a face.
    fn face(&self, at: usize) -> Option<&PeerLocked<K>>;

    /// The row at place `at`, while it holds a face, to change.
    fn face_mut(&mut self, at: usize) -> Option<&mut PeerLocked<K>>;

    /// Each row that holds a face, with its place, in the order of their places.
    fn placed<'a>(&'a self) -> impl Iterator<Item = (usize, &'a PeerLocked<K>)>
    where
        K: 'a;

    /// `read` each row that holds a face, with its place, in the order of their places:
    /// [`Self::placed`] whole, for a walk whose step is worth no call.
    fn each_placed<'a>(&'a self, read: impl FnMut(usize, &'a PeerLocked<K>))
    where
        K: 'a;

    /// The rows that hold a face in the order of their places, the dial role's first.
    fn faces<'a>(&'a self) -> impl Iterator<Item = &'a PeerLocked<K>>
    where
        K: 'a,
    {
        self.placed().map(|(_, row)| row)
    }

    /// [`Self::placed`], to change each row.
    fn placed_mut<'a>(&'a mut self) -> impl Iterator<Item = (usize, &'a mut PeerLocked<K>)>
    where
        K: 'a;

    /// The row at place `at`, held by the session and free of a face, to make a face in where it
    /// lies; `None` at a place a face holds, the dial role's among them, at a group's place, at a
    /// place the session holds no row at, and past the table.
    fn vacant(&mut self, at: usize) -> Option<&mut PeerLocked<K>>;

    /// Let go of the face at `at` where it lies, its link and its dial, the place's row staying
    /// the session's: whether one was there. The dial role's is never let go of.
    fn free(&mut self, at: usize) -> bool;

    /// Let place `at` go, the face it holds with it, as the close of that face's life ends it:
    /// what the end of the session's links leaves of each place but the dial role's, which stays.
    fn let_go_place(&mut self, at: usize);

    /// The rows that hold a face beside one of the places ([`Self::split_face`]).
    type Beside<'a>: Iterator<Item = &'a PeerLocked<K>> + Clone
    where
        Self: 'a,
        K: 'a;

    /// The row at place `at`, while it holds a face, to change, with every other row that holds
    /// one, to read: what a face's own part is written by while the other faces' parts are read.
    fn split_face(&mut self, at: usize) -> Option<(&mut PeerLocked<K>, Self::Beside<'_>)>;
}

/// Let go of the face `row` holds where it lies, its link and its dial, the row staying the
/// session's: whether it held one. The next face made in the row holds no link, no dial and none
/// of what the engine kept of the face before it.
// Out of line: a face is let go of where it lies (`FacePlaces::free`) through this one body.
#[inline(never)]
fn clear<K: PeerLink<N>, N: CountKind>(row: &mut PeerLocked<K>) -> bool {
    // The next face at the place holds no dial.
    row.dial.clear();
    if !core::mem::take(&mut row.held) {
        return false;
    }
    row.link = Link::Idle;
    row.replay = Default::default();
    row.facts = Default::default();
    row.ingress = Default::default();
    row.lost = Default::default();
    true
}

/// The rows of the session core's table beside one of its places that hold a face
/// ([`FacePlaces::split_face`]).
pub struct BesideFaces<'a, K: PeerParts, S> {
    beside: face_table::Beside<'a, PeerLocked<K>, S>,
}

impl<K: PeerParts, S> Clone for BesideFaces<'_, K, S> {
    fn clone(&self) -> Self {
        Self {
            beside: self.beside.clone(),
        }
    }
}

impl<'a, K, S> Iterator for BesideFaces<'a, K, S>
where
    K: PeerParts,
    S: face_table::PlaceStore<PeerLocked<K>>,
{
    type Item = &'a PeerLocked<K>;

    // Out of line, as `Placed::next` is.
    #[inline(never)]
    fn next(&mut self) -> Option<&'a PeerLocked<K>> {
        self.beside.find(|row| row.held)
    }
}

/// The held places of the session core's table whose row holds a face ([`FacePlaces::placed`]).
struct Placed<'a, K: PeerParts, S> {
    held: face_table::Held<'a, PeerLocked<K>, S>,
}

impl<'a, K, S> Iterator for Placed<'a, K, S>
where
    K: PeerParts,
    S: face_table::PlaceStore<PeerLocked<K>>,
{
    type Item = (usize, &'a PeerLocked<K>);

    // Out of line: every walk of the faces steps through this one body, which passes over a row
    // that holds no face, so no caller carries a filter of its own over the table's walk.
    #[inline(never)]
    fn next(&mut self) -> Option<Self::Item> {
        self.held.find(|(_, row)| row.held)
    }
}

/// [`Placed`], to change each row ([`FacePlaces::placed_mut`]).
struct PlacedMut<'a, K: PeerParts, S> {
    held: face_table::HeldMut<'a, PeerLocked<K>, S>,
}

impl<'a, K, S> Iterator for PlacedMut<'a, K, S>
where
    K: PeerParts,
    S: face_table::PlaceStore<PeerLocked<K>>,
{
    type Item = (usize, &'a mut PeerLocked<K>);

    // Out of line, as `Placed::next` is.
    #[inline(never)]
    fn next(&mut self) -> Option<Self::Item> {
        self.held.find(|(_, row)| row.held)
    }
}

impl<K, N, S, const P: usize, M, GPl, G> FacePlaces<K, N>
    for FaceTable<PeerLocked<K>, S, P, M, GPl, G>
where
    K: PeerLink<N>,
    N: CountKind,
    S: face_table::PlaceStore<PeerLocked<K>>,
    G: face_table::PlaceStore<GPl>,
{
    const TAKES: bool = P > 1;

    fn places(&self) -> usize {
        FaceTable::places(self)
    }

    fn kind(&self, at: usize) -> Option<face_table::FaceKind> {
        FaceTable::kind(self, at)
    }

    fn face(&self, at: usize) -> Option<&PeerLocked<K>> {
        FaceTable::get(self, at).filter(|row| row.held)
    }

    fn face_mut(&mut self, at: usize) -> Option<&mut PeerLocked<K>> {
        FaceTable::get_mut(self, at).filter(|row| row.held)
    }

    fn placed<'a>(&'a self) -> impl Iterator<Item = (usize, &'a PeerLocked<K>)>
    where
        K: 'a,
    {
        Placed {
            held: self.held_places(),
        }
    }

    #[inline(always)]
    fn each_placed<'a>(&'a self, mut read: impl FnMut(usize, &'a PeerLocked<K>))
    where
        K: 'a,
    {
        self.each_held(|at, row| {
            if row.held {
                read(at, row);
            }
        });
    }

    fn placed_mut<'a>(&'a mut self) -> impl Iterator<Item = (usize, &'a mut PeerLocked<K>)>
    where
        K: 'a,
    {
        PlacedMut {
            held: self.held_places_mut(),
        }
    }

    fn vacant(&mut self, at: usize) -> Option<&mut PeerLocked<K>> {
        // A group's row holds no face, and no face is made where a group lies.
        if FaceTable::kind(self, at) == Some(face_table::FaceKind::Group) {
            return None;
        }
        FaceTable::get_mut(self, at).filter(|row| !row.held)
    }

    fn free(&mut self, at: usize) -> bool {
        if FaceTable::kind(self, at) == Some(face_table::FaceKind::Dial) {
            return false;
        }
        FaceTable::get_mut(self, at).is_some_and(clear::<K, N>)
    }

    fn let_go_place(&mut self, at: usize) {
        // The place goes whole, its row dropped where it lies by the one body the table lets a
        // place go through. A table of the dial role's face alone has no other place to let go of.
        if <Self as FacePlaces<K, N>>::TAKES {
            FaceTable::let_go(self, at);
        }
    }

    type Beside<'a>
        = BesideFaces<'a, K, S>
    where
        Self: 'a,
        K: 'a;

    fn split_face<'a>(
        &'a mut self,
        at: usize,
    ) -> Option<(&'a mut PeerLocked<K>, Self::Beside<'a>)> {
        let (row, beside) = FaceTable::split_mut(self, at)?;
        if !row.held {
            return None;
        }
        Some((row, BesideFaces { beside }))
    }
}

/// A session's faces, dials and ports over the network `L`, each face kept as a row of the parts
/// `K` at a place of its own in the table `P`. The first place is the dial role's face's in a
/// session that dials, which is never taken out.
pub struct LinkSupervisor<L: SessionLinks<N>, K, N: CountKind = OneTask, S: Storage = Lent> {
    links: L,
    /// The ports the session listens on, one row for each endpoint the configuration lists, of
    /// the storage `S` of the session's own state ([`ListenRows`]): never grown. Whether they are
    /// held ([`Self::hold_ports`]), whether one is to be asked ([`Self::ports_to_ask`]) and when
    /// the first is to be listened on again (`Self::ports_again_at`, under `listen-in-background`)
    /// are kept with them, the two
    /// readings written by each change of a row as it ends, so every hold of the session reads them
    /// with no walk of the rows.
    #[cfg(feature = "listen")]
    ports: Ports<L::Listener, S>,
    /// What each port is given to wake when work of its own moves where no wait on it finds it
    /// ([`Self::wake_links_with`]): the session's wake, once its owner gave it. Only a port whose
    /// own work moves apart from its wait (a QUIC endpoint's, a serial line a link gives back)
    /// takes it, so a build with none holds no waker.
    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    port_waker: Option<core::task::Waker>,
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
    /// node is none, which is ranked by number, below every zid.
    #[cfg(feature = "listen")]
    tie: Option<(SessionZid, LinkTieOrder)>,
    /// The session's `crossing-links` (`Self::cross_links_by`): whether a link is judged by the
    /// node it reached at all. Held as the policy's own snapshot holds it, so a build whose domain
    /// is the one value keeps no byte of it and its reading is decided where the build is compiled.
    #[cfg(feature = "listen")]
    crossing: Bound<CrossingLinks, { <CrossingLinks as PolicyValue>::HELD }>,
    /// What answers, as the session's `link-takeover` says (`Self::take_over_links`), whether a
    /// link taken off a port takes the place of a link held to the same node: its package's
    /// answer, or none, which takes no link's place.
    #[cfg(feature = "link-takeover")]
    takes_over: Option<TakesOver>,
    /// Whether a second link to a node, gone the way of one that is up, is the session's link
    /// admission's to refuse (`Self::admit_links`): its `link-admission` policy. Until the
    /// session tells it, the build's.
    #[cfg(all(feature = "listen", feature = "link-admission"))]
    admits_links: bool,
    /// How often a face's link was put in, brought up or ended, or a face placed or taken out:
    /// equal at two reads, the faces whose links are up and how each names what it sends are as
    /// they were ([`Self::generation`]). A reach of a face to change what the session keeps of
    /// it, which each step makes, does not count. Wraps; only its change is read.
    generation: RisingCount,
    /// The record each face is kept as, which the session's table of its faces holds and each
    /// method that reads a face is handed ([`FacePlaces`]), and how its links' handles are counted
    /// (`N`), which a build without `listen` names in no field: the supervisor names both.
    records: core::marker::PhantomData<fn() -> (K, N)>,
    /// The storage of the ports' rows (`S`), which a build without `listen` names in no field.
    storage: core::marker::PhantomData<fn() -> S>,
    /// `resource-snapshot` — what the links let go of had counted when they went, retired in the
    /// step that lets each go, so the session's reading never falls when a link does
    /// ([`Self::message_reading`]).
    #[cfg(feature = "resource-snapshot")]
    receive_ledger: BuildReceiveLedger,
    /// `lifetime-counts` — what the links let go of had counted when they went, retired where
    /// the receive ledger retires them, so the session's totals never fall when a link does
    /// ([`Self::link_totals`]).
    #[cfg(feature = "lifetime-counts")]
    retired_totals: LinkTotals,
    /// `link-loss-count` — the messages the links let go of had lost when they went, and those lost
    /// to them after, saturating: what [`Self::messages_lost`] goes on from.
    #[cfg(feature = "link-loss-count")]
    ended_messages_lost: core::cell::Cell<u64>,
    /// `link-loss-count` — of those, the messages answered as sent, until the log says them
    /// ([`Self::take_never_left`]).
    #[cfg(feature = "link-loss-count")]
    never_left: wz_session_core::link::NeverLeft,
    /// `link-loss-count` — the bytes the streams of the links let go of took and their peers' hosts had
    /// not acknowledged as they ended, saturating at the top, which stands for a stack that counts none
    /// ([`Self::bytes_unacknowledged`]).
    #[cfg(feature = "link-loss-count")]
    ended_unacknowledged: u64,
}

impl<L: SessionLinks<N>, K, N: CountKind, S: Storage> LinkSupervisor<L, K, N, S> {
    /// The place of the links of the supervisor at `place` ([`Self::init_beside_links`]): the
    /// open makes them there, where they stay, so they are no value of its frame.
    ///
    /// # Safety
    /// `place` is aligned and valid for a supervisor.
    #[inline(always)]
    pub unsafe fn links_at(place: *mut Self) -> *mut L {
        // SAFETY: the caller's; no reference is made.
        unsafe { addr_of_mut!((*place).links) }
    }
}

impl<
        L: SessionLinks<N>,
        K: PeerLink<N, Pump = L::Pump, Dial = Dial<L::Dial>>,
        N: CountKind,
        S: SeqsGrow,
    > LinkSupervisor<L, K, N, S>
{
    /// The supervisor of a session's faces over the links written at its place
    /// ([`Self::links_at`]), its other parts written at `place`, where it stays, each once, so no
    /// supervisor is a value of the open's frame. The faces are the session's table's, handed to
    /// each method that reads them; the ports' rows are `ports`, those the open lent (`listen`);
    /// the rows a read puts its waits in are the reader's ([`WaitRows`]). Faces taken after the
    /// dial role's are numbered from 1.
    ///
    /// # Safety
    /// `place` is aligned and valid for writes of a supervisor, its links are written whole at
    /// [`Self::links_at`], and it is reached by nothing else during the call.
    #[inline(always)]
    pub unsafe fn init_beside_links(
        place: *mut Self,
        #[cfg(feature = "listen")] ports: ListenRows<L::Listener, S>,
    ) {
        // Every part named, no rest: a part the supervisor gains fails the build here until it is
        // written below.
        let _ = |Self {
                     links: _,
                     #[cfg(feature = "listen")]
                         ports: _,
                     #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
                         port_waker: _,
                     next_face: _,
                     moves: _,
                     generation: _,
                     #[cfg(feature = "listen")]
                         stood_by: _,
                     #[cfg(feature = "listen")]
                         unreached: _,
                     #[cfg(feature = "listen")]
                         tie: _,
                     #[cfg(feature = "listen")]
                         crossing: _,
                     #[cfg(feature = "link-takeover")]
                         takes_over: _,
                     #[cfg(all(feature = "listen", feature = "link-admission"))]
                         admits_links: _,
                     records: _,
                     storage: _,
                     #[cfg(feature = "resource-snapshot")]
                         receive_ledger: _,
                     #[cfg(feature = "lifetime-counts")]
                         retired_totals: _,
                     #[cfg(feature = "link-loss-count")]
                         ended_messages_lost: _,
                     #[cfg(feature = "link-loss-count")]
                         never_left: _,
                     #[cfg(feature = "link-loss-count")]
                         ended_unacknowledged: _,
                 }: &Self| {};
        // SAFETY: the caller's contract: each write is of one part of the place beside the links,
        // aligned and valid for it, written once; the two markers hold no byte.
        unsafe {
            #[cfg(feature = "listen")]
            addr_of_mut!((*place).ports).write(Ports::over(ports.0));
            #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
            addr_of_mut!((*place).port_waker).write(None);
            addr_of_mut!((*place).next_face).write(1);
            addr_of_mut!((*place).moves).write(0);
            addr_of_mut!((*place).generation).write(RisingCount::default());
            #[cfg(feature = "listen")]
            {
                addr_of_mut!((*place).stood_by).write(None);
                addr_of_mut!((*place).unreached).write(false);
                addr_of_mut!((*place).tie).write(None);
                addr_of_mut!((*place).crossing).write(Bound::default());
            }
            #[cfg(feature = "link-takeover")]
            addr_of_mut!((*place).takes_over).write(None);
            #[cfg(all(feature = "listen", feature = "link-admission"))]
            addr_of_mut!((*place).admits_links).write(true);
            #[cfg(feature = "resource-snapshot")]
            addr_of_mut!((*place).receive_ledger).write(BuildReceiveLedger::new());
            #[cfg(feature = "lifetime-counts")]
            addr_of_mut!((*place).retired_totals).write(LinkTotals::default());
            #[cfg(feature = "link-loss-count")]
            addr_of_mut!((*place).ended_messages_lost).write(core::cell::Cell::new(0));
            #[cfg(feature = "link-loss-count")]
            addr_of_mut!((*place).never_left).write(wz_session_core::link::NeverLeft::default());
            #[cfg(feature = "link-loss-count")]
            addr_of_mut!((*place).ended_unacknowledged).write(0);
        }
    }

    /// The network the links are opened on.
    pub fn links(&self) -> &L {
        &self.links
    }

    /// The face at place `at` of `faces`, while one holds it, to change what the session keeps of
    /// it: counted as a reach of a face ([`Self::moves`]).
    pub fn face_mut<'a, P: FacePlaces<K, N>>(
        &mut self,
        faces: &'a mut P,
        at: usize,
    ) -> Option<&'a mut PeerLocked<K>> {
        self.moved();
        faces.face_mut(at)
    }

    /// The faces of `faces` with their places, to change what the session keeps of each: counted
    /// as a reach of a face ([`Self::moves`]).
    pub fn faces_mut<'a, P: FacePlaces<K, N>>(
        &mut self,
        faces: &'a mut P,
    ) -> impl Iterator<Item = (usize, &'a mut PeerLocked<K>)>
    where
        K: 'a,
    {
        self.moved();
        faces.placed_mut()
    }

    /// `faces`, for a walk that names a face by its place and changes what the session keeps of
    /// it: counted as a reach of a face ([`Self::moves`]).
    pub fn places_mut<'a, P: FacePlaces<K, N>>(&mut self, faces: &'a mut P) -> &'a mut P {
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

    /// Judge two links to one node that went opposite ways as the session's `crossing-links`
    /// names (`Self::read_node`): told by the session at its open, as [`Self::tie_links_by`] is.
    /// A value outside the build's domain leaves the build's default, which the session's own
    /// snapshot, inside that domain, never names.
    #[cfg(feature = "listen")]
    pub fn cross_links_by(&mut self, crossing: CrossingLinks) {
        if let Ok(bound) = Bound::select(crossing) {
            self.crossing = bound;
        }
    }

    /// Have a link taken off a port take the place of each link held to the same node that
    /// `takes_over` answers it does (`Self::read_node`): what the session's `link-takeover`
    /// answers with (`wz_session_core::link_admission::takeover`), told by the session at its open
    /// as [`Self::cross_links_by`] is. Untold, no link takes another's place.
    #[cfg(feature = "link-takeover")]
    pub fn take_over_links(&mut self, takes_over: Option<TakesOver>) {
        self.takes_over = takes_over;
    }

    /// Whether each link is a face of its own, judged by no node it reached: `keep-each` where
    /// no admission refuses a second link, whose handshakes then settle every pair.
    #[cfg(all(feature = "listen", not(feature = "link-settings")))]
    fn keeps_each_link(&self) -> bool {
        self.crossing.get() == CrossingLinks::KeepEach && !self.refuses_second_links()
    }

    /// Whether a link that states `stated` of its crossing (`None` for the session's) is a face of
    /// its own, judged against no other link to its node: `keep-each`, its own or the session's,
    /// where no admission refuses a second link.
    #[cfg(all(feature = "listen", feature = "link-settings"))]
    fn keeps_each(&self, stated: Option<CrossingLinks>) -> bool {
        stated.unwrap_or_else(|| self.crossing.get()).in_build() == CrossingLinks::KeepEach
            && !self.refuses_second_links()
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
    pub fn message_reading<P: FacePlaces<K, N>>(&self, faces: &P) -> BuildMessageReading {
        self.receive_ledger
            .total(faces.placed().filter_map(|(_, place)| counted(&place.link)))
    }

    /// `resource-snapshot` — keep in [`Self::message_reading`] what a link that is no face's had
    /// received as it was let go of: a group's join, whose owner reads the joins up beside it.
    #[cfg(feature = "resource-snapshot")]
    pub fn retire_reading(&mut self, gone: &BuildMessageReading) {
        self.receive_ledger.retire(gone);
    }

    /// `lifetime-counts` — [`Self::retire_reading`] of what such a link had counted, kept in
    /// [`Self::link_totals`].
    #[cfg(feature = "lifetime-counts")]
    pub fn retire_totals(&mut self, gone: &LinkTotals) {
        self.retired_totals.absorb(gone);
    }

    /// `lifetime-counts` — what the faces' links have counted since the session began, those
    /// held now and those let go of, as totals that only grow. Asked under the lock the links are
    /// let go of under, a link that goes is in the retired totals or among the links held, never
    /// in both or in neither.
    #[cfg(feature = "lifetime-counts")]
    pub fn link_totals<P: FacePlaces<K, N>>(&self, faces: &P) -> LinkTotals {
        let mut totals = self.retired_totals;
        for (_, place) in faces.placed() {
            if let Some(live) = totaled(&place.link) {
                totals.absorb(&live);
            }
        }
        // Their one count, which a session that keeps no totals reads too.
        totals.lost_messages = self.messages_lost(faces);
        totals
    }

    /// `link-loss-count` — the messages the faces' links lost since the session began, in the life
    /// of each link held now and of each let go of, saturating: a count that only grows. Asked under
    /// the lock the links are let go of under, as `Self::link_totals` is.
    #[cfg(feature = "link-loss-count")]
    pub fn messages_lost<P: FacePlaces<K, N>>(&self, faces: &P) -> u64 {
        faces
            .placed()
            .filter_map(|(_, place)| lost_of(&place.link))
            .fold(self.ended_messages_lost.get(), u64::saturating_add)
    }

    /// `link-loss-count` — count `messages` lost that no link held now counts: those a link let go
    /// of had lost, and those of senders that waited for its room and came back after.
    #[cfg(feature = "link-loss-count")]
    pub fn retire_lost(&self, messages: u64) {
        let lost = &self.ended_messages_lost;
        lost.set(lost.get().saturating_add(messages));
    }

    /// `link-loss-count` — `left` beside what the links let go of were answered as sent for and never
    /// sent ([`Self::take_never_left`]).
    #[cfg(feature = "link-loss-count")]
    pub fn retire_never_left(&mut self, left: wz_session_core::link::NeverLeft) {
        self.never_left.add(left);
    }

    /// `link-loss-count` — [`Self::retire_never_left`] of a link let go of, whose stream's bytes its
    /// peer's host had not acknowledged are kept in [`Self::bytes_unacknowledged`] too.
    #[cfg(feature = "link-loss-count")]
    fn retire_ended(&mut self, left: wz_session_core::link::NeverLeft) {
        let bytes = if left.unacknowledged.uncounted() {
            u64::MAX
        } else {
            left.unacknowledged.bytes().into()
        };
        self.ended_unacknowledged = self.ended_unacknowledged.saturating_add(bytes);
        self.retire_never_left(left);
    }

    /// `link-loss-count` — the bytes the streams of the links let go of took and their peers' hosts had
    /// not acknowledged as they ended, since the session began; `u64::MAX` once the stack of one of them
    /// counted none.
    #[cfg(feature = "link-loss-count")]
    pub fn bytes_unacknowledged(&self) -> u64 {
        self.ended_unacknowledged
    }

    /// `link-loss-count` — what [`Self::take_never_left`] would answer, which it still does.
    #[cfg(feature = "link-loss-count")]
    pub fn never_left(&self) -> wz_session_core::link::NeverLeft {
        self.never_left
    }

    /// `link-loss-count` — the messages the links let go of answered as sent and never sent, since
    /// this was last asked: what the log says of them, each once.
    #[cfg(feature = "link-loss-count")]
    pub fn take_never_left(&mut self) -> wz_session_core::link::NeverLeft {
        core::mem::take(&mut self.never_left)
    }

    /// The count of the reaches of a face or a port to change it, and of the ports that came to
    /// be asked, since the session began: equal at two reads, no face and no port was changed
    /// through the supervisor between them, and a face's link moved on only by its task, whose
    /// end the session's runtime counts (`CoopLocalSet::tasks_ended`).
    pub fn moves(&self) -> u32 {
        self.moves
    }

    /// Count one reach of a face or a port to change it ([`Self::moves`]): an owner that reached a
    /// face uncounted, and left it something a reader of the count follows, says so here.
    pub fn moved(&mut self) {
        self.moves = self.moves.wrapping_add(1);
    }

    /// The count of the changes of the faces' links since the session began: what a send planned
    /// over the links that were up reads to know the plan still holds. Equal at two reads, no
    /// face's link was put in, brought up or ended, and no face placed or taken out, between them.
    pub fn generation(&self) -> u64 {
        self.generation.get()
    }

    /// Count one change of the faces' links ([`Self::generation`]).
    fn regenerated(&mut self) {
        self.generation.wrote();
    }

    /// Whether a port is to be asked at the next step: one that listens and is asked at every
    /// step, unless the ports are held (`Self::hold_ports`), a port a wait found ready being asked
    /// off what the wait marked (`PortsFound`); one whose open is under way; and one whose refusal the session
    /// has not judged yet. A port to be listened on again is due at its time instead
    /// (`Self::ports_again_at`), so a session that waits for it is not stepped before. Never
    /// in a build without `listen`, which holds no port.
    pub fn ports_to_ask(&self) -> bool {
        #[cfg(feature = "listen")]
        {
            self.ports.asked()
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

    /// The row at the free place `at` of `faces`, holding a face from then until the face is
    /// dropped, no link and no dial in it, to make the face in where it lies; `None` at the dial
    /// role's place, at a place another face holds, and past the table.
    pub fn hold_place<'a, P: FacePlaces<K, N>>(
        &mut self,
        faces: &'a mut P,
        at: usize,
    ) -> Option<&'a mut PeerLocked<K>> {
        self.moved();
        self.regenerated();
        let row = faces.vacant(at)?;
        row.held = true;
        Some(row)
    }

    /// Drop the face at `at` of `faces` where it lies, its place free of a face from then, its row
    /// the session's to let go of after: the number it was known by. The dial role's is
    /// never dropped. No other face moves.
    pub fn drop_face<P: FacePlaces<K, N>>(&mut self, faces: &mut P, at: usize) -> Option<FaceId> {
        self.moved();
        self.regenerated();
        let place = faces.face(at)?;
        let id = place.id;
        // Read before the face goes, and retired only if it went: the dial role's never does.
        #[cfg(feature = "resource-snapshot")]
        let gone = counted(&place.link);
        #[cfg(feature = "lifetime-counts")]
        let gone_totals = totaled(&place.link);
        #[cfg(feature = "link-loss-count")]
        let gone_lost =
            lost_of(&place.link).zip(place.link.placed().map(LinkCounts::take_never_left));
        // The face's dial, if it dialled, goes with it from its place's row.
        let freed = faces.free(at);
        #[cfg(feature = "resource-snapshot")]
        if let Some(gone) = gone.filter(|_| freed) {
            self.receive_ledger.retire(&gone);
        }
        #[cfg(feature = "lifetime-counts")]
        if let Some(gone) = gone_totals.filter(|_| freed) {
            self.retired_totals.absorb(&gone);
        }
        #[cfg(feature = "link-loss-count")]
        if let Some((lost, left)) = gone_lost.filter(|_| freed) {
            self.retire_lost(lost);
            self.retire_ended(left);
        }
        freed.then_some(id)
    }

    /// Begin `dial`, which its holder keeps until its face is made, over the stack of these links
    /// `over` names, and ask it nothing: the link made in the call, for the face to be given beside
    /// the dial ([`Self::put_begun`]). Refused with why when the endpoint does not read, names a
    /// host no dial of a name reaches over these links, or the network refuses every address at
    /// once; the caller names the endpoint.
    pub fn begin_dial<Q: Storage, H: MadeHold<L::Body, N, Made = K::MadeBy>>(
        &self,
        dial: &mut Dial<L::Dial>,
        over: DialOver,
        texts: &EndpointTexts<Q>,
        hold: &mut H,
    ) -> Result<Option<K::MadeBy>, Refusal> {
        dial.step_on::<N, L, Q, H>(&self.links, hold, 0, texts, Some(over), || false)
            .transpose()
    }

    /// Listen on `at`, read from `text`, the port in `row` of the list the session listens on,
    /// whose links are stated for the endpoint in row `endpoint` of the session's texts when the
    /// session states one. The stack is handed the text (`SessionLinks::open_listener_for`).
    /// [`LinkOpenError::Exhausted`], the stack not asked, when `row` is past the rows the ports
    /// were given ([`ListenRows`]).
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
        let ports = &mut self.ports;
        #[cfg(any(feature = "quic", feature = "serial"))]
        let waker = self.port_waker.as_ref();
        self.links.listen_in(at, text, Some(row), |listener| {
            #[cfg(any(feature = "quic", feature = "serial"))]
            if let Some(waker) = waker {
                listener.wake_on_progress(waker);
            }
            Self::keep_listener(ports, listener, row, endpoint)
        })?;
        self.moved();
        Ok(())
    }

    /// [`Self::listen`] over the stack a link stated to ride `carrier` rides
    /// (`SessionLinks::listen_on_in`, `link-settings`).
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
        let ports = &mut self.ports;
        #[cfg(any(feature = "quic", feature = "serial"))]
        let waker = self.port_waker.as_ref();
        self.links
            .listen_on_in(at, text, Some(row), carrier, |listener| {
                #[cfg(any(feature = "quic", feature = "serial"))]
                if let Some(waker) = waker {
                    listener.wake_on_progress(waker);
                }
                Self::keep_listener(ports, listener, row, endpoint)
            })?;
        self.moved();
        Ok(())
    }

    /// Whether the port in `row` has its row of the rows the ports were given ([`ListenRows`]).
    #[cfg(feature = "listen")]
    fn room_for_port(&mut self, row: usize) -> bool {
        Self::port_row(self.ports.edit().rows(), row).is_some()
    }

    /// The row of the port in `row` of `rows`, the rows before it made free where the table
    /// holds none of them yet: `None` past the rows the ports were given.
    #[cfg(feature = "listen")]
    fn port_row(
        rows: &mut BoundedVec<PortRow<L::Listener>, ENDPOINT_TEXT_ROWS, S>,
        row: usize,
    ) -> Option<&mut PortRow<L::Listener>> {
        while rows.len() <= row {
            if !rows.make_room() {
                return None;
            }
            let _ = rows.push(PortRow::Free);
        }
        rows.get_mut(row)
    }

    /// The ports the session holds, in the order of their rows.
    #[cfg(feature = "listen")]
    fn held_ports(&self) -> impl Iterator<Item = &Listening<L::Listener>> + '_ {
        self.ports.rows().iter().filter_map(PortRow::held)
    }

    /// Whether the session holds a port: one whose hold ([`Self::hold_ports`]) changes what is
    /// taken and waited on. A session with none has nothing to hold, whatever its handshakes.
    #[cfg(feature = "listen")]
    fn holds_ports(&self) -> bool {
        self.held_ports().next().is_some()
    }

    /// Whether `on` is the socket a port the session holds reads together with the links taken on
    /// it (`LinkListener::links_wait`): the entry of a link that shares its port's socket.
    #[cfg(all(feature = "listen", not(feature = "session-slot")))]
    pub fn port_waits_on(&self, on: WaitOn) -> bool {
        self.held_ports()
            .filter_map(|listening| listening.listener.as_ref())
            .any(|listener| listener.links_wait() == Some(on))
    }

    /// What wakes the reader of the link that the one whose reader `opening` wakes puts an end to by
    /// its OpenAck, of whichever port the session holds (`LinkListener::link_beside`). A build whose
    /// sessions hold no port (`listen`) has no such link: a port its host reads by itself ends the
    /// old one as it writes that OpenAck.
    #[cfg(all(
        feature = "listen",
        feature = "udp-listen",
        not(feature = "session-slot")
    ))]
    pub fn link_beside(&self, opening: &core::task::Waker) -> Option<core::task::Waker> {
        self.held_ports()
            .filter_map(|listening| listening.listener.as_ref())
            .find_map(|listener| listener.link_beside(opening))
    }

    /// Keep `listener`, the port in `row` of `ports`, its links stated for the endpoint in row
    /// `endpoint`. A port listened on again takes the place of the one refused in its row, which
    /// keeps its pace until it listens, so the ports the open made room for are all the session
    /// holds. The supervisor's own fields but the ports are its caller's: the links that opened the
    /// listener hand it here themselves (`SessionLinks::listen_in`).
    #[cfg(feature = "listen")]
    fn keep_listener(
        ports: &mut Ports<L::Listener, S>,
        listener: L::Listener,
        row: usize,
        endpoint: Option<usize>,
    ) -> Result<(), LinkOpenError> {
        let state = match listener.opening() {
            PortOpen::Listening => PortState::Listening,
            PortOpen::UnderWay | PortOpen::Refused(_) => PortState::UnderWay,
        };
        let mut ports = ports.edit();
        let Some(slot) = Self::port_row(ports.rows(), row) else {
            return Err(LinkOpenError::Exhausted);
        };
        if let PortRow::Held(again) = slot {
            again.listener = Some(listener);
            again.endpoint = endpoint;
            again.on = None;
            again.sleep(false);
            again.state = state;
            #[cfg(feature = "listen-in-background")]
            if state == PortState::Listening {
                again.pace = None;
            }
            return Ok(());
        }
        // A port first listened on behind the open keeps the pace its refusals left until it
        // listens, as a port listened on again in its row does.
        #[cfg(feature = "listen-in-background")]
        let pace = match *slot {
            PortRow::Apart { pace, .. } if state != PortState::Listening => Some(pace),
            _ => None,
        };
        *slot = PortRow::Held(Listening {
            listener: Some(listener),
            endpoint,
            on: None,
            #[cfg(any(feature = "quic", feature = "serial"))]
            asleep: false,
            state,
            #[cfg(feature = "listen-in-background")]
            pace,
            #[cfg(feature = "link-capacity")]
            full: Doublings::new(),
            #[cfg(feature = "listen-set")]
            held_apart: false,
        });
        Ok(())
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
            for listener in self
                .held_ports()
                .filter_map(|listening| listening.listener.as_ref())
            {
                listener.wake_on_progress(&waker);
            }
            self.port_waker = Some(waker);
        }
    }

    /// Whether the port `listening` listens: one kept listening, or one under way its stack has
    /// since answered listens. One refused, or to be listened on again, does not.
    #[cfg(feature = "listen")]
    fn port_listens(listening: &Listening<L::Listener>) -> bool {
        match listening.state {
            PortState::Listening => true,
            PortState::UnderWay => listening
                .listener
                .as_ref()
                .is_some_and(|listener| listener.opening() == PortOpen::Listening),
            PortState::Refused => false,
            #[cfg(feature = "listen-in-background")]
            PortState::Again(_) => false,
        }
    }

    /// Whether a port of the session listens (`Self::port_listens`): never in a build without
    /// `listen`.
    pub fn ports_listening(&self) -> bool {
        #[cfg(feature = "listen")]
        {
            self.held_ports().any(Self::port_listens)
        }
        #[cfg(not(feature = "listen"))]
        {
            false
        }
    }

    /// Judge a refusal of the network of the port in `row`, its open's or a listen again's: its
    /// next try read by `next` off the pace the port's row keeps (`None` for its first refusal),
    /// the port kept, asked for nothing, to be listened on again then; once `next` answers none
    /// the port is let go of. Whether the port is kept. A row past the ports' rows keeps nothing.
    /// Only the `listen-in-background` policy listens on a refused port again, and one that broke is
    /// whatever the policy.
    #[cfg(feature = "listen-in-background")]
    pub fn port_refused(
        &mut self,
        row: usize,
        next: impl FnOnce(Option<RetryPace>) -> Option<(RetryPace, u64)>,
    ) -> bool {
        let Some((pace, at_us)) = next(self.port_kept_pace(row)) else {
            if self
                .ports
                .rows()
                .get(row)
                .is_some_and(|port| !matches!(port, PortRow::Free))
            {
                self.let_go_port(row);
            }
            return false;
        };
        let mut ports = self.ports.edit();
        match ports.rows().get_mut(row) {
            Some(PortRow::Held(listening)) => {
                listening.end_listener(PortState::Again(at_us));
                listening.pace = Some(pace);
                self.moves = self.moves.wrapping_add(1);
            }
            // A port that never listened has no listener to hold its row: it is kept apart.
            _ => {
                Self::keep_apart(ports.rows(), row, pace, at_us);
                self.moves = self.moves.wrapping_add(1);
            }
        }
        true
    }

    /// When the first port to be listened on again is, on the session's clock: `None` for none.
    #[cfg(feature = "listen-in-background")]
    #[inline]
    pub fn ports_again_at(&self) -> Option<u64> {
        let (at_us, _) = self.ports.again();
        (at_us != u64::MAX).then_some(at_us)
    }

    /// Keep the port in `row`, which never listened and so has no listener to hold its row, apart
    /// in its row, listened on again at `at_us` and at `pace` from then on. Past the rows the
    /// ports were given it is not kept, and the session goes on without it, as with a retry that
    /// is over.
    #[cfg(feature = "listen-in-background")]
    fn keep_apart(
        rows: &mut BoundedVec<PortRow<L::Listener>, ENDPOINT_TEXT_ROWS, S>,
        row: usize,
        pace: RetryPace,
        at_us: u64,
    ) {
        if let Some(slot) = Self::port_row(rows, row) {
            *slot = PortRow::Apart { pace, at_us };
        }
    }

    /// Count one more link of the port in `row` refused for the count of links its endpoint states:
    /// how many were since the session listened on it, where the log is to be told
    /// (`Doublings::count`), and never in a build whose endpoints state no count.
    #[cfg(feature = "listen")]
    pub fn count_full(&mut self, row: usize) -> Option<u32> {
        #[cfg(feature = "link-capacity")]
        {
            match self.ports.edit().rows().get_mut(row)? {
                PortRow::Held(listening) => listening.full.count(),
                _ => None,
            }
        }
        #[cfg(not(feature = "link-capacity"))]
        {
            let _ = row;
            None
        }
    }

    /// Let go of the port in `row`.
    #[cfg(feature = "listen")]
    pub fn let_go_port(&mut self, row: usize) {
        self.moved();
        if let Some(slot) = self.ports.edit().rows().get_mut(row) {
            *slot = PortRow::Free;
        }
    }

    /// The row of the first port to be listened on again whose time came by `now_us`, on the
    /// session's clock (`Self::ports_again_at`).
    #[cfg(feature = "listen-in-background")]
    #[inline]
    pub fn port_due_again(&self, now_us: u64) -> Option<usize> {
        let (at_us, row) = self.ports.again();
        (at_us != u64::MAX && at_us <= now_us).then_some(row)
    }

    /// Whether the port in `row`, due at `now_us` (`Self::port_due_again`), is listened on again
    /// then, by the pace its row keeps (`RetryPace::tries_at`): its retry is over otherwise.
    #[cfg(feature = "listen-in-background")]
    #[inline]
    pub fn port_tries_at(&self, row: usize, now_us: u64) -> bool {
        self.port_kept_pace(row)
            .is_none_or(|pace| pace.tries_at(now_us))
    }

    /// Whether the open left the port in `row` listening or on its way to, and it is held since: what
    /// its stack answered of it then says that its endpoint is one to listen on.
    #[cfg(feature = "listen-in-background")]
    pub fn port_stood(&self, row: usize) -> bool {
        matches!(self.ports.rows().get(row), Some(PortRow::Held(_)))
    }

    /// Whether the port in `row` is retried: refused, or broken, and not listening since.
    #[cfg(feature = "listen-in-background")]
    pub fn port_retried(&self, row: usize) -> bool {
        self.port_kept_pace(row).is_some()
    }

    /// How many times in a row the port in `row`, to be listened on again, was refused so far
    /// (`RetryPace::waits`): `0` for one that listens, and in a build whose log is told of none.
    #[cfg(feature = "listen-in-background")]
    pub fn port_refusals(&self, row: usize) -> u32 {
        self.port_kept_pace(row).map_or(0, |pace| pace.waits())
    }

    /// The pace the refusals of the port in `row` left it, where one did.
    #[cfg(feature = "listen-in-background")]
    fn port_kept_pace(&self, row: usize) -> Option<RetryPace> {
        match self.ports.rows().get(row)? {
            PortRow::Held(listening) => listening.pace,
            PortRow::Apart { pace, .. } => Some(*pace),
            PortRow::Free => None,
        }
    }

    /// Whether the session holds any port, listening, under way, or to be listened on again:
    /// never in a build without `listen`.
    pub fn listens(&self) -> bool {
        #[cfg(feature = "listen")]
        {
            self.ports
                .rows()
                .iter()
                .any(|port| !matches!(port, PortRow::Free))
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
        self.listening_rows().map(|(_, at)| at)
    }

    /// [`Self::listening`], each with the row its port has in the list the session listens on,
    /// which names its endpoint (`EndpointTexts::listen_text`).
    #[cfg(feature = "listen")]
    pub fn listening_rows(&self) -> impl Iterator<Item = (usize, Locator)> + '_ {
        let ports = self.ports.rows().iter().enumerate();
        ports.filter_map(|(row, port)| {
            let listening = port.held().filter(|port| Self::port_listens(port))?;
            Some((row, listening.listener.as_ref()?.local()))
        })
    }

    /// Hold the ports while `held`, or let them go: a held port has no connection taken off it
    /// ([`Self::accept_at`]) and no wait names it ([`Self::put_session_waits`]), so a connection that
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
        if !self.holds_ports() {
            return;
        }
        if self.ports.held() != held {
            self.ports.edit().hold(held);
            #[cfg(feature = "udp-listen")]
            self.tell_holds();
            self.moved();
        }
    }

    /// Hold apart each port whose row `held` answers `true` for, and let go of the others held
    /// apart: a port held apart is asked for nothing and named by no wait, as every port is while
    /// the ports are held ([`Self::hold_ports`]), so a connection to it waits on it while the
    /// other ports take theirs. What a session states of the ports of a listener entry whose
    /// handshakes are as many as the entry admits (`listen-set`). A change is a move of the ports;
    /// a hold that changes nothing is none.
    #[cfg(feature = "listen-set")]
    pub fn hold_rows(&mut self, held: impl Fn(usize) -> bool) {
        let moves = self.ports.rows().iter().enumerate().any(|(row, port)| {
            matches!(port, PortRow::Held(listening) if listening.held_apart != held(row))
        });
        if !moves {
            return;
        }
        for (row, port) in self.ports.edit().rows().iter_mut().enumerate() {
            if let PortRow::Held(listening) = port {
                listening.held_apart = held(row);
            }
        }
        #[cfg(feature = "udp-listen")]
        self.tell_holds();
        self.moved();
    }

    /// Tell each port whether it is held now ([`LinkListener::hold`]). A port let go of with a
    /// source in its book is asked from this step on ([`Self::ports_to_ask`]): its links' reads took
    /// the source off the socket while it was held, so the wait it was last named by finds none.
    #[cfg(all(feature = "listen", feature = "udp-listen"))]
    fn tell_holds(&mut self) {
        let mut ports = self.ports.edit();
        let held = ports.held();
        for port in ports.rows().iter_mut() {
            let PortRow::Held(listening) = port else {
                continue;
            };
            let held = listening.held_by(held);
            let Some(listener) = listening.listener.as_ref() else {
                continue;
            };
            listener.hold(held);
            if !held && !listener.asked_when_ready() {
                listening.on = None;
            }
        }
    }

    /// Take a connection off the port in row `at`, `found` whether the read's wait found it ready
    /// (`LinkWait::port_row`), its link written in the place `hold` hands (`Link`): `None` past the
    /// ports' rows,
    /// and `Idle` for a row that holds no port, or one kept to be listened on again, for a port
    /// a wait names that the read's wait did not find ready, and for a port that listens
    /// while the ports are held ([`Self::hold_ports`]). A port broken for good keeps its row, its
    /// listener let go of, for the session to judge. A port whose open is still under way is asked for no connection; its open
    /// is looked at held or not, so a refusal is answered while the handshakes run.
    #[cfg(feature = "listen")]
    pub fn accept_at<H: MadeHold<L::Body, N>>(
        &mut self,
        at: usize,
        found: bool,
        hold: &mut H,
    ) -> Option<Accepted<H::Made>> {
        let mut ports = self.ports.edit();
        let held = ports.held();
        let slot = ports.rows().get_mut(at)?;
        let PortRow::Held(listening) = &mut *slot else {
            return Some(Accepted::Idle);
        };
        // A refused port holds no listener, and is asked for nothing.
        let Some(listener) = listening.listener.as_ref() else {
            return Some(Accepted::Idle);
        };
        match listening.ask_for(held) {
            Ask::Port => {}
            Ask::Not => return Some(Accepted::Idle),
            Ask::Open => match listener.opening() {
                // Listening from this step, and asked at once if it is asked as one that listens.
                PortOpen::Listening => {
                    listening.state = PortState::Listening;
                    #[cfg(feature = "listen-in-background")]
                    {
                        listening.pace = None;
                    }
                    if !listening.asked_now(held) {
                        return Some(Accepted::Idle);
                    }
                }
                PortOpen::UnderWay => return Some(Accepted::Idle),
                PortOpen::Refused(why) => {
                    listening.end_listener(PortState::Refused);
                    return Some(Accepted::Refused(at, why));
                }
            },
        }
        // A port a wait names is asked only where the read's wait found it ready: under a stream of
        // input a step a batch would otherwise ask the stack for a connection that is not there.
        if listening.on.is_some() && !found {
            return Some(Accepted::Idle);
        }
        // The holder's place is handed the stack, which writes it exactly when it answers `Link`.
        let answer = hold.open(&listener.link_cells(), |place| {
            let taken = listener.accept_in(place);
            Ok((taken == Taken::Link, taken))
        });
        let (made, taken) = match answer {
            Ok(answer) => answer,
            Err(refused) => (None, Taken::of(refused)),
        };
        // An accept that set work of the port's own under way (a handshake) leaves no wait the
        // port named to find it: it is asked at every step from this one on, not once a wait
        // gathered anew reads it, which a wait on the seat written before would not name. A
        // port whose accept starts no work is not asked again
        // (`LinkListener::accept_may_start_work`).
        if listener.accept_may_start_work()
            && listening.on.is_some()
            && !listener.asked_when_ready()
        {
            listening.on = None;
            self.moves = self.moves.wrapping_add(1);
        }
        Some(match (made, taken) {
            (Some(made), Taken::Link) => Accepted::Link(made, listening.endpoint, at),
            // A link the holder holds none of was not taken.
            (_, Taken::Link | Taken::Nothing) => Accepted::Idle,
            // The connection still waits on the port, which the next step asks again; one the
            // memory had no room for goes, and the port that took it stands as well.
            (_, Taken::NoRoom) => Accepted::Idle,
            (_, Taken::Gone) => {
                listening.end_listener(PortState::Refused);
                Accepted::Broken(at)
            }
        })
    }

    /// Give the face at `at` the link `link`, in place of the one it holds, which is let go of
    /// with the dial its place's row held. A dial is given with [`Self::put_dial`].
    // Never inlined: a look's handshake end, its loss, its take-out, its close and its dial each put
    // a link through this one body.
    #[inline(never)]
    pub fn put_link<P: FacePlaces<K, N>>(
        &mut self,
        faces: &mut P,
        at: usize,
        link: Link<K::Placed, K::Made>,
    ) {
        if let Some(place) = self.relink(faces, at, link) {
            Dial::let_go_in(&mut place.dial);
        }
    }

    /// Give the face at `at` the dial `dial`, under way, in place of the link it holds, which is
    /// let go of: the dial is written into the face's place's row of the dials, where its link
    /// says it lies. A dial for a face past the table is let go of.
    pub fn put_dial<P: FacePlaces<K, N>>(&mut self, faces: &mut P, at: usize, dial: Dial<L::Dial>) {
        if let Some(place) = self.relink(faces, at, Link::Dialing) {
            #[cfg(feature = "link-times")]
            place.life.dial_addresses(dial.begun.walk.left());
            place.dial.put(dial);
        }
    }

    /// Give the face at `at` `link`, in place of the one it held, which is let go of: the face's
    /// place, its row of the dials for the caller to write; `None` past the table.
    // Always inlined: it has few callers, each writing a link it knows (no link, often), and out
    // of line its body is larger than the calls would save. The dial is written by the caller,
    // from its own frame, so it is moved through no call.
    #[inline(always)]
    fn relink<'a, P: FacePlaces<K, N>>(
        &mut self,
        faces: &'a mut P,
        at: usize,
        link: Link<K::Placed, K::Made>,
    ) -> Option<&'a mut PeerLocked<K>> {
        self.regenerated();
        self.moved();
        let place = faces.face_mut(at)?;
        self.link_in(place, link);
        Some(place)
    }

    /// Write `link` in `place`, in place of the one it held, which is let go of.
    #[inline(always)]
    fn link_in(&mut self, place: &mut PeerLocked<K>, link: Link<K::Placed, K::Made>) {
        #[cfg(feature = "resource-snapshot")]
        if let Some(gone) = counted(&place.link) {
            self.receive_ledger.retire(&gone);
        }
        #[cfg(feature = "lifetime-counts")]
        if let Some(gone) = totaled(&place.link) {
            self.retired_totals.absorb(&gone);
        }
        #[cfg(feature = "link-loss-count")]
        if let Some(loss) = place.link.placed().and_then(LinkCounts::link_loss) {
            self.retire_lost(loss.messages_this_life);
            K::life_lost(place, loss);
        }
        #[cfg(feature = "link-loss-count")]
        if let Some(gone) = place.link.placed() {
            self.retire_ended(gone.take_never_left());
        }
        place.link = link;
    }

    /// The dial under way of the face at `at`, in its place's row of the dials: `None` for a
    /// face that holds no dial, one whose dial made its link, and one past the table.
    pub fn face_dial<'a, P: FacePlaces<K, N>>(
        &self,
        faces: &'a P,
        at: usize,
    ) -> Option<&'a Dial<L::Dial>> {
        let place = faces.face(at)?;
        place
            .dial
            .as_ref()
            .filter(|_| matches!(place.link, Link::Dialing))
    }

    /// Whether the dial a face's row of the dials `dials` holds names what it waits on now
    /// ([`PendingDial::answer_wait`]), so a read's wait ends at its answer and its face's life is
    /// owed a look by its deadline alone: `false` for a row that holds no dial.
    pub fn dial_names_answer(&self, dials: &DialPlace<L::Dial>) -> bool {
        self.dials_name_answers()
            && dials
                .as_ref()
                .and_then(|dial| dial.begun.pending.as_ref()?.answer_wait())
                .is_some()
    }

    /// Let go of the dial of the face at `at`, which is over: the endpoint it dialled, the
    /// session's own in `row`, the row the face's life dialled it to, unless the dial names one
    /// apart, which the refusal names. `None` for a face that held no dial, whose link is left as
    /// it is, and for one past the table. Out of line: a dial that answered and one that failed
    /// are each ended here.
    #[inline(never)]
    pub fn end_dial<P: FacePlaces<K, N>>(
        &mut self,
        faces: &mut P,
        at: usize,
        row: usize,
    ) -> Option<EndpointAt> {
        self.moved();
        let place = faces.face_mut(at)?;
        if !end_dialing(&mut place.link) {
            return None;
        }
        let dialled = place.dial.as_ref()?.named.refused_at(row);
        Dial::let_go_in(&mut place.dial);
        Some(dialled)
    }

    /// Dial the endpoint of the session's own that the life of the face at `at` dials, over the
    /// stack `over` names, in place of the link the face holds: the dial is begun in the face's
    /// row, and asked there once when that step returned (`Self::step_dial`). The input the face's life
    /// takes, the dial under way while the network has not answered. `texts` writes the endpoint. A dial for a
    /// face past the table is not begun, and reads as under way. The time the dial is given up at
    /// is its face's life's, read once the ask returned, so a host whose ask blocks (a refused
    /// loopback connect on Windows) does not spend the dial's time on it.
    pub fn dial<P: FacePlaces<K, N>, Q: Storage, H: MadeHold<L::Body, N, Made = K::MadeBy>>(
        &mut self,
        faces: &mut P,
        at: usize,
        over: DialOver,
        texts: &EndpointTexts<Q>,
        hold: &mut H,
    ) -> LinkInput {
        self.put_link(faces, at, Link::Dialing);
        let Some(place) = faces.face_mut(at) else {
            return LinkInput::DialPending;
        };
        place
            .dial
            .insert(Dial::named(DialNamed::default(), Begun::default()));
        self.step_dial(place, Some(over), None, texts, hold)
            .or_else(|| self.step_dial(place, None, None, texts, hold))
            .unwrap_or(LinkInput::DialPending)
    }

    /// Put `dial`, begun before its face was made ([`Self::begin_dial`]), in the face at `at`, in
    /// place of the link it holds, to be asked at the face's next read ([`Self::put_dial`]): the
    /// input the face's life takes, the dial under way. The link `made` as the dial began is held
    /// by the face for its handshake in the dial's place, and that read answers the dial made
    /// ([`Self::read_face`]), so the life is told the made link by the look that carries out what
    /// it asks. A dial or a link for a face past the table is let go of.
    pub fn put_begun<P: FacePlaces<K, N>>(
        &mut self,
        faces: &mut P,
        at: usize,
        dial: Dial<L::Dial>,
        made: Option<K::MadeBy>,
    ) -> LinkInput {
        self.put_dial(faces, at, dial);
        if let Some((made, place)) = made.zip(faces.face_mut(at)) {
            K::hold_made(place, made);
        }
        LinkInput::DialPending
    }

    /// A face the caller holds, whose handshake completed, holds its link up: the link it holds is
    /// the one its handshake ran over, and is now one the session's sends go through, a change of
    /// the faces' links ([`Self::generation`]).
    pub fn establish(&mut self) {
        self.regenerated();
    }

    /// Whether a face other than `id` holds the node `zid` or brings a link to it up: its link is
    /// up or in its handshake, and reaches that node, each face's number read off its row in
    /// `rows`.
    pub fn node_is_held<P: FacePlaces<K, N>>(&self, faces: &P, zid: &[u8], id: FaceId) -> bool {
        // Where the session takes faces off a port, the scan the judging of two links asks too.
        #[cfg(feature = "listen")]
        {
            self.link_to_node(faces, zid, id, false, NodeLinks::Any)
                .is_some()
        }
        #[cfg(not(feature = "listen"))]
        {
            faces.placed().any(|(_, place)| {
                place.id != id && place.link.wire().is_some_and(|wire| wire.reaches(zid))
            })
        }
    }

    /// What the face at `at` holds: its role, and what its link came to since it
    /// was last read at `now_us`, as the input its life takes. The answer of a dial under way is
    /// asked here; once it answers, the dial is let go of and its answer placed
    /// (`Self::step_dial`). A handshake that
    /// completed is read as established even when its link ended after. A face past the table
    /// reads as one taken besides the dial role's whose link moved nothing. The role is the
    /// place's ([`FacePlaces::role_at`]): the dial role's face is never dropped
    /// ([`Self::drop_face`]). A table of the dial role's face alone reads every place in that role,
    /// and holds no other face to hold a node. `texts` are the session's endpoints, as
    /// a dial's endpoint is read (`Dial::endpoint_text`). This is the one reading of a face's link for its life: every
    /// owner that steps a face's life reads it here.
    // Always inlined: an engine reads its faces in one place, its look at a face's life, which
    // this is the body of.
    #[inline(always)]
    pub fn read_face<P: FacePlaces<K, N>, Q: Storage, H: MadeHold<L::Body, N, Made = K::MadeBy>>(
        &mut self,
        faces: &mut P,
        at: usize,
        now_us: u64,
        texts: &EndpointTexts<Q>,
        hold: &mut H,
    ) -> FaceNews {
        let role = faces.role_at(at);
        let Some(place) = faces.face_mut(at) else {
            return FaceNews {
                role,
                input: LinkInput::Tick,
                closed_by_peer: false,
            };
        };
        let life = &place.life;
        let Some(wire) = place.link.wire() else {
            // A face is read here while it has no link, and past here at each step after.
            core::hint::cold_path();
            let phase = life.phase();
            let dialled = match place.link {
                // A dial is asked only while its face's link is that dial, which has no wire
                // (`Self::put_dial`).
                Link::Dialing => self.step_dial(place, None, Some(now_us), texts, hold),
                // A link made as its dial began, held for its handshake while its life still dials
                // (`Self::put_begun`), is the dial's answer.
                Link::Made(_) if matches!(phase, LinkPhase::Dialing { .. }) => {
                    Some(LinkInput::DialMade)
                }
                _ => None,
            };
            let input = if let Some(input) = dialled {
                input
            } else {
                // The departure of the link it lost, which the dial role's face waits for before
                // it dials again where its departures are held for watchers.
                #[cfg(feature = "connectivity")]
                let input = K::read_departure(place);
                #[cfg(not(feature = "connectivity"))]
                let input = LinkInput::Tick;
                // A life stands by with its link let go of (`Held` of
                // `sources/session/unicast_link.scxml`), so only here is a stand-by read.
                #[cfg(feature = "listen")]
                let input = if role == LinkRole::Dial && phase == LinkPhase::Held {
                    let id = place.id;
                    self.read_stand_by(faces, id).unwrap_or(input)
                } else if place.life.stays_beside() && phase == LinkPhase::Held {
                    let id = place.id;
                    self.read_stand_beside(faces, at, id).unwrap_or(input)
                } else {
                    input
                };
                input
            };
            return FaceNews {
                role,
                input,
                closed_by_peer: false,
            };
        };
        // The life reads its link off the wire: an establishment only in its handshake, whose end
        // alone can find the node it reached held by another face, and an end at every phase.
        let read = life.read_link(now_us, || wire.established(), || wire.over());
        // A handshake this end closed for a reason no second dial answers (`Refusal::retries`), or
        // for an answer it refused, of a link the open waits on, ends the open's retry: a session
        // that goes on without the link dials its endpoint on, as zenoh's peer does whatever a
        // connection ended with, and so does one whose open waited for no link
        // (`UnicastLink::dial_behind`). One whose node would answer a second dial otherwise is
        // dialled anew ahead of that (`UnicastLink::dial_anew`).
        let answers_anew = read.over && wire.answers_anew();
        // Its link went with a Close of this try alone; where none came, a message was lost.
        let closed = answers_anew && wire.closed_by_peer();
        let refused = read.over
            && (wire.refused_answer()
                || wire
                    .close_reason()
                    .is_some_and(|reason| !Refusal::HandshakeClosed(reason).retries()));
        // Asked only where the build may take a peer's Close as final.
        let closed_by_peer = wz_session_core::link_life::PEER_CLOSE_MAY_BE_FINAL
            && read.input == LinkInput::Ended
            && wire.closed_by_peer();
        drop(wire);
        #[cfg(feature = "listen")]
        let (id, phase) = (place.id, life.phase());
        let anew = answers_anew && place.life.dial_anew(now_us, closed);
        if refused
            && !anew
            && (place.life.rests_when_unreached() || !place.life.end_retry())
            && matches!(role, LinkRole::Dial | LinkRole::Added { .. })
            && matches!(place.life.phase(), LinkPhase::Handshaking { .. })
        {
            wz_session_core::diag_warn!(
                "endpoint {} to dial: this end refused what the node answered its handshake with; \
                 dialled again at the open's pace",
                place.life.endpoint_row()
            );
        }
        // A link that did nothing the life reads is judged by no node.
        #[cfg(feature = "listen")]
        let input = if read.over || read.input != LinkInput::Tick {
            let input = self.read_node(faces, at, id, role, phase, read);
            if input == LinkInput::HeldElsewhere {
                self.stand_beside(faces, at, id, phase);
            }
            input
        } else {
            read.input
        };
        #[cfg(not(feature = "listen"))]
        let input = read.input;
        FaceNews {
            role,
            input,
            closed_by_peer,
        }
    }

    /// What the handshake of the link of the face at `at` comes to for its life as it completes,
    /// read as [`Self::read_face`] reads one that did: [`LinkInput::Established`] where the link
    /// comes up, and what its node refuses it for otherwise. [`LinkInput::Tick`], and nothing
    /// judged, of a face whose life awaits no handshake.
    #[cfg(feature = "listen")]
    pub fn read_handshake<P: FacePlaces<K, N>>(&mut self, faces: &P, at: usize) -> LinkInput {
        let Some(place) = faces.face(at).filter(|place| place.life.awaits_handshake()) else {
            return LinkInput::Tick;
        };
        let read = LinkRead {
            input: LinkInput::Established,
            over: false,
        };
        let (id, phase) = (place.id, place.life.phase());
        self.read_node(faces, at, id, faces.role_at(at), phase, read)
    }

    /// What the dial role's face, whose number is `id`, reads of the node it stands by for:
    /// that no other face holds it, `None` while one does.
    #[cfg(feature = "listen")]
    fn read_stand_by<P: FacePlaces<K, N>>(&self, faces: &P, id: FaceId) -> Option<LinkInput> {
        let held = !P::shares_nodes()
            || self
                .stood_by
                .is_some_and(|node| self.node_is_held(faces, node.as_slice(), id));
        if held {
            None
        } else if self.unreached {
            Some(LinkInput::NodeUnreached)
        } else {
            Some(LinkInput::NodeFree)
        }
    }

    /// The node the face at `at` stands by for while another face holds it, the dial role's or one
    /// added to an endpoint; `None` for a face that does not stand by.
    #[cfg(feature = "listen")]
    pub fn stands_by_for<P: FacePlaces<K, N>>(&self, faces: &P, at: usize) -> Option<SessionZid> {
        let life = &faces.face(at)?.life;
        if life.phase() != LinkPhase::Held {
            None
        } else if life.role() == LinkRole::Dial {
            self.stood_by
        } else {
            life.stood_by().map(|(node, _)| node)
        }
    }

    /// The face at `at`, numbered `id`, whose link ended in `phase` at a node another face holds,
    /// stands by for that node, where it is one added to an endpoint and stays
    /// ([`UnicastLink::stays_beside`]): kept in its own life, as each such face stands by for a
    /// node of its own. The dial role's is these links' to keep (`Self::read_node`).
    #[cfg(feature = "listen")]
    fn stand_beside<P: FacePlaces<K, N>>(
        &self,
        faces: &mut P,
        at: usize,
        id: FaceId,
        phase: LinkPhase,
    ) {
        let Some(node) = faces
            .face(at)
            .filter(|place| place.life.stays_beside())
            .and_then(|place| place.link.wire()?.node())
        else {
            return;
        };
        let reached = phase == LinkPhase::Up || self.reaches(faces, &node, id);
        if let Some(place) = faces.face_mut(at) {
            place.life.stand_by(node, reached);
        }
    }

    /// What the added face at `at`, numbered `id`, reads of the node it stands by for, as the dial
    /// role's does (`Self::read_stand_by`): that no other face holds it, `None` while one does. A
    /// link that reached the node is noted while the face reads it, so one that came up and ended
    /// between two of its reads leaves the node read unreached, which its next wait dials.
    #[cfg(feature = "listen")]
    fn read_stand_beside<P: FacePlaces<K, N>>(
        &self,
        faces: &mut P,
        at: usize,
        id: FaceId,
    ) -> Option<LinkInput> {
        let stood_by = faces.face(at).and_then(|place| place.life.stood_by());
        let Some((node, reached)) = stood_by else {
            return Some(LinkInput::NodeFree);
        };
        if !self.node_is_held(faces, node.as_slice(), id) {
            return Some(if reached {
                LinkInput::NodeFree
            } else {
                LinkInput::NodeUnreached
            });
        }
        if !reached && self.reaches(faces, &node, id) {
            if let Some(place) = faces.face_mut(at) {
                place.life.stand_by(node, true);
            }
        }
        None
    }

    /// Whether a link of a face other than `id` completed its handshake at `node`.
    #[cfg(feature = "listen")]
    fn reaches<P: FacePlaces<K, N>>(&self, faces: &P, node: &SessionZid, id: FaceId) -> bool {
        self.link_to_node(faces, node.as_slice(), id, false, NodeLinks::Reached)
            .is_some()
    }

    /// Take a step of the dial in `row` over these links, where it lies (`crate::dial::step`): begun
    /// over the stack `begin` names, or asked where none is named. Place what the step came to in the
    /// row (`Self::place_answer`). `now_us` is the time of the read of the face that asks, `None` for
    /// the two steps a dial's beginning takes, whose time the life counts from their report. The input the face's life takes, `None` while the network has not
    /// answered, and for a row that holds no dial. `texts` are the session's endpoints, which an
    /// address passed to is begun as an address of. Out of line and cold: a dial just begun and one
    /// under way at a read of its face are asked in this one body, and no read once a link is made
    /// reaches it.
    #[cold]
    #[inline(never)]
    fn step_dial<Q: Storage, H: MadeHold<L::Body, N, Made = K::MadeBy>>(
        &mut self,
        row: &mut PeerLocked<K>,
        begin: Option<DialOver>,
        now_us: Option<u64>,
        texts: &EndpointTexts<Q>,
        hold: &mut H,
    ) -> Option<LinkInput> {
        let endpoint_row = row.life.endpoint_row();
        // The faces lie apart from the links, so that a refused address can begin its host's next
        // on the links while its face is held.
        let dial = row.dial.as_mut()?;
        let left = dial.begun.walk.left();
        let life = &row.life;
        let late = || now_us.is_some_and(|now| life.dial_deadline().is_some_and(|at| now >= at));
        let answer =
            dial.step_on::<N, L, Q, H>(&self.links, hold, endpoint_row, texts, begin, late);
        if let Some(answer) = answer {
            return Some(self.place_answer(row, answer));
        }
        #[cfg(feature = "link-times")]
        row.life.dial_addresses(dial.begun.walk.left());
        // The next address of a host is given its time by the life, which gives the first its own
        // at the report of the dial's first ask.
        if let Some(now) = now_us {
            if dial.begun.walk.left() != left {
                row.life.dial_passed(now);
            }
        }
        None
    }

    /// Place what the dial in `row` came to: the link it made held in the row for its handshake
    /// ([`PeerLink::hold_made`]), or why the network refused kept in the row
    /// ([`wz_session_core::face_table::FaceUp::keep`]), named by the endpoint the dial reached, the
    /// session's own its face's life dials unless the dial names one apart; the dial let go of and
    /// the face holding no link. A dial that made its link lets go of the stack's dial alone, and
    /// what it names stays where it lies until the link is placed. The input the face's life takes.
    // Out of line, so a step's frame, which the stack's open runs under, holds none of it.
    #[cold]
    #[inline(never)]
    fn place_answer(
        &mut self,
        row: &mut PeerLocked<K>,
        answer: Result<K::MadeBy, Refusal>,
    ) -> LinkInput {
        // Only an answered dial changes the face: a read that finds it as it was moves nothing,
        // so a session whose faces are settled stays settled across its reads.
        self.moved();
        end_dialing(&mut row.link);
        match answer {
            Ok(opened) => {
                if let Some(dial) = row.dial.as_mut() {
                    dial.begun.pending = None;
                }
                K::hold_made(row, opened);
                LinkInput::DialMade
            }
            Err(why) => {
                let endpoint_row = row.life.endpoint_row();
                if let Some(dial) = row.dial.as_ref() {
                    row.up.keep(dial.named.refused_at(endpoint_row), why);
                }
                Dial::let_go_in(&mut row.dial);
                // A refusal no retry answers ends the open's retry, where a link of these links'
                // kind can meet one at all.
                if N::MEMORY_REFUSES && !why.retries() {
                    row.life.end_retry();
                }
                LinkInput::DialRefused
            }
        }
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
    /// to an endpoint of a node the session holds dials that node no further, unless its session
    /// dials a lost endpoint again ([`UnicastLink::stays_beside`]), where it stands by as the dial
    /// role's does. A node the dial
    /// role stood by for is free where a link reached it, the dial role's own or one it stood by
    /// for, and unreached where the stand-by began at a handshake cut and every link it stood by
    /// for went without completing its own: the node then answered nothing, and the life walks on
    /// by its retry where a free node is dialled at once (`LinkInput::NodeUnreached`). Only a
    /// table that takes faces besides the dial role's has another face to hold a node.
    ///
    /// Under `link-takeover` `package`, in a build with the feature of that name, a link taken off
    /// a port that comes up ends each link held to its node that the package answers it takes the
    /// place of, and once it ended one is judged against no other (`Self::take_over`), whichever
    /// rule judges the rest.
    ///
    /// Under `keep-each` no link that comes up is judged by its node: one that comes up beside
    /// another to its node is kept. A handshake that ended without coming up at a node another
    /// face holds is read by that node all the same, whichever face's it is: what a face dials
    /// for, or was dialled for, is a session with the node behind its link, and that session
    /// stands, so the endpoint has had its answer, as zenoh's runtime dials a configured endpoint
    /// only until a session over it opens (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `async fn peers_connector_retry(`) and zenoh-pico's peer marks a connect locator done once
    /// it was added (`vendor/zenoh-pico/src/transport/manager.c` @
    /// `peer->_state = _Z_PENDING_PEER_STATE_DONE;`). The
    /// dial role whose handshake was cut there stands by for the node, and so does one whose link
    /// up ended there, under either rule (`link.held` of
    /// `sources/session/unicast_link.scxml`): what it dials for is a session with the node, and
    /// that session stands, so it dials again only once no face holds the node, as zenoh's runtime dials again only the endpoints of a session that
    /// closed (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `pub(super) fn closed_session(session: &RuntimeSession) {`) and zenoh-pico's peer dials no
    /// lost peer again (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
    /// `// Peer will be dropped thanks to the error`).
    #[cfg(feature = "listen")]
    #[allow(clippy::too_many_arguments)]
    fn read_node<P: FacePlaces<K, N>>(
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
        let own = faces.face(at).and_then(|face| face.link.wire());
        #[cfg(not(feature = "link-settings"))]
        let keeps_each = self.keeps_each_link();
        // A link whose endpoint states its own crossing is read by it, the session's otherwise.
        #[cfg(feature = "link-settings")]
        let keeps_each = self.keeps_each(own.as_ref().and_then(FaceSession::crossing));
        let node = own.as_ref().and_then(FaceSession::node);
        // The link of a face that stays, ended up with its node reached, stands by as a handshake
        // cut there.
        let cut_up = input == LinkInput::Ended
            && phase == LinkPhase::Up
            && (role == LinkRole::Dial
                || faces
                    .face(at)
                    .is_some_and(|place| place.life.stays_beside()));
        if cut_up || over {
            if let Some(node) = node.filter(|node| self.node_is_held(faces, node.as_slice(), id)) {
                if role == LinkRole::Dial {
                    self.stood_by = Some(node);
                    // A handshake over here reached no node; whether a link it stands by for
                    // did is read off those links.
                    self.unreached = !cut_up && !self.reaches(faces, &node, id);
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
                // A link taken off a port takes the place of the established ones taken from the
                // same node before it where the session's `link-takeover` says so: the node opened
                // a new session, its end of the held one gone with no word that reached this end.
                // A link that took one's place is judged against no other.
                #[cfg(feature = "link-takeover")]
                let took_over = !own_dialled
                    && self.takes_over.is_some_and(|takes_over| {
                        self.take_over(
                            faces,
                            node.as_slice(),
                            id,
                            takes_over,
                            #[cfg(feature = "transport-multilink")]
                            own.joins(),
                        )
                    });
                #[cfg(not(feature = "link-takeover"))]
                let took_over = false;
                // A link kept each has no rival to be judged against.
                let rival = if keeps_each || took_over {
                    None
                } else {
                    self.link_to_node(
                        faces,
                        node.as_slice(),
                        id,
                        own_dialled,
                        NodeLinks::Rival {
                            #[cfg(feature = "transport-multilink")]
                            joins: own.joins(),
                        },
                    )
                };
                if let Some((rival_at, dialled)) = rival {
                    let tie = self.tie;
                    // A node the session has not been told is none, which no order of nodes' ids
                    // need place: by number it is below every zid, so the link it dialled is kept.
                    let (local, order) = match &tie {
                        Some((zid, order)) => (zid.as_slice_apart(), *order),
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
                        // it held the other, stands by for the node once its link has ended. Its
                        // peer is told and nothing more is sent on it, but what the peer sent on it
                        // before it read so is the program's still, so it is read until the peer
                        // ends it, or for a lease (`wz_session_core::drive::lease_wake_deadline`).
                        Some(SecondLink::Replace) => {
                            if faces.role_at(rival_at) == LinkRole::Dial {
                                self.stood_by = Some(node);
                                self.unreached = false;
                            }
                            if let Some(wire) =
                                faces.face(rival_at).and_then(|face| face.link.wire())
                            {
                                wire.tell_end();
                            }
                        }
                    }
                }
            }
        }
        input
    }

    /// End each link but `id`'s held to the node `zid` that `takes_over` answers the link `id`,
    /// taken off a port after them, takes the place of (`link-takeover` `package`), handed each
    /// as the session holds it: dialled or taken, established or in its handshake.
    /// Each link's session is ended with nothing more written on it, so no Close reaches whatever
    /// answers at its peer's address now, and its face goes as one whose link was lost. A link that
    /// ran the multilink extension beside a new one that ran it too (`joins`) is a link of the
    /// same session, and stands. Whether one was ended.
    #[cfg(feature = "link-takeover")]
    fn take_over<P: FacePlaces<K, N>>(
        &self,
        faces: &P,
        zid: &[u8],
        id: FaceId,
        takes_over: TakesOver,
        #[cfg(feature = "transport-multilink")] joins: bool,
    ) -> bool {
        let mut took = false;
        for (_, place) in faces.placed() {
            if Some(place.id) == Some(id) {
                continue;
            }
            let Some(wire) = place.link.wire() else {
                continue;
            };
            if !wire.reaches(zid) {
                continue;
            }
            #[cfg(feature = "transport-multilink")]
            if joins && wire.joins() {
                continue;
            }
            if !takes_over(held_link(zid, wire.dialled(), wire.established())) {
                continue;
            }
            wire.abort();
            took = true;
        }
        took
    }

    /// Whether the face at `at` holds a link its life brought up.
    #[cfg(feature = "listen")]
    fn is_up<P: FacePlaces<K, N>>(faces: &P, at: usize) -> bool {
        faces
            .face(at)
            .is_some_and(|place| place.life.phase() == LinkPhase::Up)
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
    fn link_to_node<P: FacePlaces<K, N>>(
        &self,
        faces: &P,
        zid: &[u8],
        id: FaceId,
        own_dialled: bool,
        asked: NodeLinks,
    ) -> Option<(usize, bool)> {
        faces.placed().find_map(|(place_at, place)| {
            if Some(place.id) == Some(id) {
                return None;
            }
            let wire = place.link.wire()?;
            // A link told its end carries nothing more to the node: it holds the node for no
            // question, and is no link's rival.
            if !wire.reaches(zid) || wire.told_end() {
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
                // Two links to one node are judged against each other only where each is judged
                // by its node, its own statement or the session's read alike at both ends: a link
                // that keeps each is no rival of one that does not.
                #[cfg(feature = "link-settings")]
                NodeLinks::Rival { .. } if self.keeps_each(wire.crossing()) => false,
                NodeLinks::Rival { .. } if self.refuses_second_links() => wire.established(),
                NodeLinks::Rival { .. } => dialled != own_dialled,
            };
            found.then_some((place_at, dialled))
        })
    }

    /// The node the link of the face at `at`, numbered `id`, reached, when another face holds
    /// that node or brings a link to it up: what the dial role's face stands by for once its
    /// handshake is over. Read before the link's task is ended.
    pub fn held_node<P: FacePlaces<K, N>>(
        &self,
        faces: &P,
        at: usize,
        id: FaceId,
    ) -> Option<SessionZid> {
        let node = faces.face(at)?.link.wire()?.node()?;
        if !self.node_is_held(faces, node.as_slice(), id) {
            return None;
        }
        Some(node)
    }

    /// End the handshake of the face at `at` that is over, say why, and let go of its link: `loss`,
    /// how its session's one record of the end reads (`SessionLinkActions::handshake_loss`), where
    /// it says more than the Close this end staged for it
    /// ([`HandshakeLoss::says_more_than_its_close`]), else that Close, else `loss`, and unanswered
    /// where the record was told nothing, as nothing ended it before the deadline it was given up
    /// at. A face's view of its link holds nothing of the record, its task's end included. The
    /// link's task is told to end once it is read, and the face holds no link after. A face that
    /// holds no link ended with it.
    pub fn end_handshake<P: FacePlaces<K, N>>(
        &mut self,
        faces: &mut P,
        at: usize,
        loss: Option<HandshakeLoss>,
    ) -> HandshakeEnd {
        // Read before the link is let go. Its task is ended and its link let go of through the
        // bodies every end and put of a link goes through (`Self::abort_link`, `Self::put_link`),
        // not through copies of them in the look that ends the handshake.
        let (closed, loss) = match faces.face(at).and_then(|face| face.link.wire()) {
            Some(wire) => match loss {
                Some(told) if told.says_more_than_its_close() => (None, told),
                told => (
                    wire.close_reason(),
                    told.unwrap_or(HandshakeLoss::Unanswered),
                ),
            },
            None => (None, HandshakeLoss::LinkLost),
        };
        self.abort_link(faces, at);
        self.put_link(faces, at, Link::Idle);
        closed.map_or(HandshakeEnd::Ended(loss), HandshakeEnd::Closed)
    }

    /// End the task of the link of the face at `at`, if it holds one.
    /// Out of line: a face's poll, the bring-up of a link and the end of a handshake end a link in
    /// several places.
    #[inline(never)]
    pub fn abort_link<P: FacePlaces<K, N>>(&self, faces: &P, at: usize) {
        if let Some(wire) = faces.face(at).and_then(|face| face.link.wire()) {
            wire.abort();
        }
    }

    /// Have every face's link write what it owes its stack, as far as the stack takes it now, so
    /// a link whose stack has room by now gives back the outbound slot its frame held, and its
    /// session offer the batches it keeps behind that frame: the failure of the first link whose
    /// stack failed its write ([`FaceWire::write_owed_now`]), every link written all the same.
    #[cfg(wz_link_owes)]
    pub fn write_owed_now<P: FacePlaces<K, N>>(&self, faces: &P) -> Result<(), LostCause> {
        let mut wrote = Ok(());
        for wire in faces.placed().filter_map(|(_, place)| place.link.wire()) {
            wrote = wrote.and(wire.write_owed_now());
        }
        wrote
    }

    /// The place of the first face whose link owes its stack the rest of a frame, or `None` where no
    /// link owes: what a wait that ends only once every link wrote all it was handed reads, in one
    /// walk of the faces.
    #[cfg(wz_link_owes)]
    pub fn first_owed<P: FacePlaces<K, N>>(&self, faces: &P) -> Option<usize> {
        faces
            .placed()
            .find(|(_, place)| place.link.wire().is_some_and(|wire| wire.owes_write()))
            .map(|(at, _)| at)
    }

    /// What a publish that waits for an outbound slot waits on, where no other thread reads or
    /// sends: each face's link that owes its stack the rest of a frame, for its room, and for its
    /// input too while the link reads it ahead (`FaceWire::read_ahead`). A link whose stack gives
    /// no wait is not in it. `None` where the peer of one left: it owes nothing more, and the send
    /// after finds it so.
    ///
    /// `reads_on` reads the links where nothing reads any beside the wait and it may last: every other
    /// link is read ahead too, and waited on for its input while its buffer has room, or the store that
    /// takes what comes past it does. The peer of such a one that leaves ends no wait but its own link's.
    #[cfg(wz_link_owes)]
    pub fn owing_waits<P: FacePlaces<K, N>>(
        &self,
        faces: &P,
        reads_on: Option<&dyn ReadsOn>,
    ) -> Option<OwingWaits> {
        let mut waits = OwingWaits::new_static();
        for (at, place) in faces.placed() {
            let Some(wire) = place.link.wire() else {
                continue;
            };
            let owes = wire.owes_write();
            if !owes && reads_on.is_none() {
                continue;
            }
            let ahead = match reads_on {
                Some(reads) => reads.read(at, &mut |store| wire.read_ahead(ReadBy::Reader(store))),
                None => wire.read_ahead(ReadBy::Sender),
            };
            let input = match ahead {
                Some(input) => input,
                None if reads_on.is_none_or(|reads| reads.own() == at) => return None,
                None => continue,
            };
            let Some(on) = wire.input_wait() else {
                continue;
            };
            let wait = match (owes, input) {
                (true, true) => LinkWait::input_or_room(on),
                (true, false) => LinkWait::room(on),
                (false, true) => LinkWait::input(on),
                (false, false) => continue,
            };
            // A link keeps the rest it owes in its own slot, so more may owe than the room holds:
            // the wait is for the first, and the write after it looks at every link.
            if waits.push(wait).is_err() {
                break;
            }
        }
        Some(waits)
    }

    /// Let go of every dial under way, whose connection is then not made, and of every port.
    pub fn end_dials_and_ports<P: FacePlaces<K, N>>(&mut self, faces: &mut P) {
        self.moved();
        for (_, place) in faces.placed_mut() {
            if end_dialing(&mut place.link) {
                Dial::let_go_in(&mut place.dial);
            }
        }
        #[cfg(feature = "listen")]
        self.ports.edit().rows().clear();
    }

    /// Begin the end of the session's links, waiting for none of them: every port it listens on is let go of first, as
    /// zenoh's close deletes each listener before it closes its transports
    /// (`io/zenoh-transport/src/unicast/manager.rs` @ `let _ = pl.del_listener(ep).await;`), so
    /// a closed session is reached at none whatever still holds it; then every face's link,
    /// whatever it is doing, after `each` is shown the face, its established session told it
    /// ends ([`FaceSession::tell_end`]). Whether that tell writes a Close is the link's session's
    /// to say, as the session's dialect set it: a session whose original closes with nothing said
    /// leaves its peers to read the end of the link. Either way every link writes what it holds
    /// before its stream ends, as zenoh's link drains its pipeline onto the wire before it goes
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `// Drain the transmission pipeline and write remaining bytes on the wire`), and as
    /// zenoh-pico's put has written its bytes to the socket before it returns
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `static z_result_t _z_transport_tx_flush_buffer(`). Every peer is told
    /// before any link is waited for, as zenoh's close pushes its Close on every link before it
    /// deletes the transport (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `p.push_transport_message(msg, Priority::Background);`), and the links are drained side by
    /// side ([`drain_closes`], a turn of each at a time, [`Self::close_turn`]), so the end waits for its slowest link and not for the sum of
    /// them. A table of one face that closes by no turns ([`FacePlaces::closes_side_by_side`]) has its
    /// link's own end tell its peer and drain the close on the link's stream ([`FaceSession::end`]),
    /// the one path a close takes there. Every link is ended here, so whatever its face's close does after waits
    /// for nothing and writes nothing. Each face's life is closed after, by its owner, which lets
    /// go of what the close asks ([`Self::put_link`]); the dial role's face stays, with no
    /// link and no redial, and the others go ([`FacePlaces::let_go_place`]).
    pub fn tell_end<P: FacePlaces<K, N>>(&mut self, faces: &mut P) {
        wz_session_core::diag_debug!(
            target: wz_session_core::diag::LINK_TARGET,
            "the session's end tells each of its links its end"
        );
        self.regenerated();
        self.moved();
        #[cfg(feature = "listen")]
        self.ports.edit().rows().clear();
        for (_, face) in faces.placed_mut() {
            // A link made for the face and never placed has no peer to tell: it goes with the
            // dial that made it.
            if matches!(face.link, Link::Made(_)) {
                face.link = Link::Idle;
            }
            if P::closes_side_by_side() {
                if let Some(wire) = face.link.wire() {
                    wire.tell_close();
                }
            }
        }
    }

    /// End every link of `faces` told its end ([`Self::tell_end`]): what the last turn of the drain
    /// of their closes does ([`Self::close_turn`]), or, in a table of one face whose link's own end
    /// drains its close, all there is to do. A link the drain ended is told
    /// nothing again.
    pub fn finish_end<P: FacePlaces<K, N>>(&self, faces: &P) {
        for face in faces.faces() {
            if let Some(wire) = face.link.wire() {
                wire.close();
                wire.abort();
            }
        }
    }

    /// [`Self::finish_end`] but for each link `leaves` names that owes its stack still at `now`.
    #[inline(always)]
    fn finish_end_but<P: FacePlaces<K, N>>(&self, faces: &P, now: u64, leaves: &impl LeavesOwing) {
        for face in faces.faces() {
            if let Some(wire) = face.link.wire() {
                if leaves.leaves(&wire) && matches!(wire.close_turn(now), CloseTurn::Owes { .. }) {
                    continue;
                }
                wire.close();
                wire.abort();
            }
        }
    }

    /// One turn of the drain of the closes of the links of `faces` told they end
    /// (`FaceWire::tell_close`), at `now` on the drain's clock, waiting for nothing: every link
    /// writes what it owes as far as its stack takes it now (`FaceWire::close_turn`), and one that
    /// owes still leaves in `on` the wait for its room, where its stack names one. One that wrote all
    /// and has its peer to read to the peer's end (`CloseTurn::Reads`) is waited for no more: whoever
    /// holds the link's read side reads it out (`SessionDatagramLink::read_out_turn`), or the link's
    /// drop. Where that is the drain's own thread, between two of these turns (`DrainRest`), what a peer
    /// sends ends the wait as room does. A drain left with links whose place another thread holds alone
    /// is over, since a holder may be waiting for the session this
    /// end holds, and each such link is closed whole by its holder as it lets go
    /// (`FaceSite::leave_while`). A link whose stack runs timers of its own (QUIC's) bounds the
    /// wait by the next of them, which its next turn runs. The turn that finds no link owing ends
    /// every link ([`Self::finish_end`]), but for one `leaves` names, which it does not wait for: the
    /// link is left owing, and its session's caller gives it its further turns. One `once` names, of
    /// whether it is the program's ([`FaceWire::by_the_program`]), is offered what it holds once: where
    /// it owes still, and `leaves` does not name it, it is ended by this turn as by one past its due,
    /// what it owes counted lost: at the close's limit ([`CLOSE_OVER_US`]) where one that is not the
    /// program's would be too.
    #[inline(never)]
    pub fn close_turn<P: FacePlaces<K, N>>(
        &self,
        faces: &P,
        now: u64,
        on: &mut OwingWaits,
        rest: &mut DrainRest,
        once: impl Fn(bool) -> bool,
        leaves: &impl LeavesOwing,
    ) -> DrainTurn {
        // Its one link's own end drains the close.
        if !P::closes_side_by_side() {
            self.finish_end(faces);
            return DrainTurn::Drained { read_us: 0 };
        }
        // Past every due while no link owes: a close's due lies below the clock's end.
        let mut first_due = u64::MAX;
        let mut read_by = 0;
        for wire in faces.placed().filter_map(|(_, place)| place.link.wire()) {
            let turn = wire.close_turn(now);
            match turn {
                CloseTurn::Owes { due_us } | CloseTurn::OwesUnheard { due_us }
                    if leaves.leaves(&wire) =>
                {
                    read_by = read_by.max(due_us);
                }
                CloseTurn::Owes { due_us } | CloseTurn::OwesUnheard { due_us } => {
                    if once(wire.by_the_program()) {
                        let over = once(false);
                        let _ = wire.close_turn(if over { CLOSE_OVER_US } else { u64::MAX });
                        continue;
                    }
                    first_due = first_due.min(due_us);
                    rest.for_room(on, &wire, matches!(turn, CloseTurn::Owes { .. }));
                    #[cfg(wz_link_steps)]
                    if let Some(ms) = wire.step_due_ms() {
                        let us = ms.saturating_mul(1_000);
                        rest.step_us = Some(rest.step_us.map_or(us, |first| first.min(us)));
                    }
                }
                CloseTurn::Reads { due_us } => {
                    read_by = read_by.max(due_us);
                    rest.for_input(on, &wire);
                }
                // Nothing tells the drain that the place came free.
                CloseTurn::Held => rest.look(),
                CloseTurn::Ended | CloseTurn::Asks => {}
            }
        }
        if first_due == u64::MAX {
            self.finish_end_but(faces, now, leaves);
            return DrainTurn::Drained {
                read_us: read_by.saturating_sub(now),
            };
        }
        DrainTurn::Owes {
            left_us: first_due.saturating_sub(now),
        }
    }

    /// One turn that reads the peer of each link of `faces` out, at `now` on the clock of the drain
    /// beside it ([`Self::close_turn`]), waiting for nothing: made by the thread that reads each of
    /// the links, inside a call that a read of one of them made, whose own row that read holds. The
    /// link whose unit that call was handed answers [`CloseTurn::Held`], its reader's to read on:
    /// whether none did.
    #[cfg(any(test, wz_closes_by_turns))]
    #[inline(never)]
    pub fn read_out_turn<P: FacePlaces<K, N>>(&self, faces: &P, now: u64) -> bool {
        let mut each = true;
        for wire in faces.placed().filter_map(|(_, place)| place.link.wire()) {
            each &= wire.read_out_turn(now) != CloseTurn::Held;
        }
        each
    }
}

/// Which links a session's close leaves owing their stack a write rather than wait for its room
/// ([`LinkSupervisor::close_turn`]): those whose peer can make none while the close waits.
pub trait LeavesOwing {
    /// Whether `link` is one of them, asked of a link that owes.
    fn leaves(&self, link: &impl FaceSession) -> bool;
}

/// A close that waits for each of its links.
pub struct WaitsForEach;

impl LeavesOwing for WaitsForEach {
    #[inline(always)]
    fn leaves(&self, _link: &impl FaceSession) -> bool {
        false
    }
}

/// How the wait between two turns of the drain of a session's closes is made
/// ([`LinkSupervisor::close_turn`]): what the caller says of the peers' reads beside it, and what the
/// turn says of the waits it named.
#[derive(Clone, Copy, Debug, Default)]
pub struct DrainRest {
    /// Whether the drain's own thread reads the peer of each link between its turns
    /// ([`LinkSupervisor::read_out_turn`]): what one sends then ends a wait too, as a peer may have to
    /// send before it reads on, and its end is heard as it comes. Of a drain that does not, a link's
    /// input would end every wait at once, read by nothing.
    hears: bool,
    /// Whether no other thread waits on what the waits name meanwhile (`LinkWaits::parks_for_room`).
    apart: bool,
    /// Whether something is waited for that tells nobody that it came, so the wait is a look.
    looks: bool,
    /// How long until the first timer of a link's own stack, which the link's next turn runs: of a wait
    /// and not of a peer's silence.
    #[cfg(wz_link_steps)]
    step_us: Option<u64>,
}

impl DrainRest {
    /// That of a drain whose thread reads the peers where `hears`, alone in its waits where `apart`.
    pub const fn of(hears: bool, apart: bool) -> Self {
        Self {
            hears,
            apart,
            looks: false,
            #[cfg(wz_link_steps)]
            step_us: None,
        }
    }

    /// Something is waited for that no wait names.
    pub fn look(&mut self) {
        self.looks = true;
    }

    /// Name in `on` the room of `wire`, which owes its stack a write, and what its peer sends where the
    /// drain hears it and a turn `reads` it.
    fn for_room(&mut self, on: &mut OwingWaits, wire: &impl FaceWire, reads: bool) {
        let room = wire.room_wait();
        match room {
            Some(at) if reads && self.input_of(wire) == room => {
                self.name(on, Some(LinkWait::input_or_room(at)));
            }
            _ => {
                self.name(on, room.map(LinkWait::room));
                if reads {
                    self.for_input(on, wire);
                }
            }
        }
    }

    /// Name in `on` what the peer of `wire` sends, where the drain hears it.
    fn for_input(&mut self, on: &mut OwingWaits, wire: &impl FaceWire) {
        if self.hears {
            self.name(on, self.input_of(wire).map(LinkWait::input));
        }
    }

    fn input_of(self, wire: &impl FaceWire) -> Option<WaitOn> {
        self.hears.then(|| wire.input_wait()).flatten()
    }

    fn name(&mut self, on: &mut OwingWaits, wait: Option<LinkWait>) {
        self.looks |= wait.is_none_or(|wait| on.push(wait).is_err());
    }
}

/// What one turn of the drain of a session's closes came to ([`LinkSupervisor::close_turn`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrainTurn {
    /// A link owes its stack a write still, and the next turn is due in `left_us` microseconds.
    Owes {
        /// Until the first due of the links that owe.
        left_us: u64,
    },
    /// Every link wrote what it owed, and is ended, but for those left owing ([`LeavesOwing`]).
    Drained {
        /// How long, in microseconds, the links left owing and those whose peers are still to be read
        /// to their ends are given for it, by whoever holds their read sides; naught where none is.
        read_us: u64,
    },
}

/// Drain the closes of a session's links, each `turn` one turn of all of them at the time it reads
/// ([`LinkSupervisor::close_turn`]), side by side: the wait between turns ends on room on
/// any of them or at the first link's due, whichever comes first, so each link is held
/// to its own close's wait and the whole drain to its slowest link's. Nothing tells of a byte a peer's
/// stack took, so a wait is no longer than the drain may go without hearing of the peers
/// ([`hears_within_us`]), and it is a tick where something waited for tells nobody that it came, or
/// where the stack's waits end before room does (`LinkWaits::parks_for_room`). Each turn is handed the
/// close's own clock (`CloseDrain::clock`) and reads it by the session's; the waits are counted on
/// it here. Links none of which names a wait are looked at again after a sleep.
///
/// The wait is made here and never in a turn, so a caller whose turn takes the session's lock waits
/// with nothing held: the peer a wait is for may be read by a thread that needs that lock. Answers
/// what the last turn did ([`DrainTurn::Drained`]).
#[inline(never)]
pub fn drain_closes<W: LinkWaits>(
    drain: CloseDrain<'_, W>,
    mut turn: impl FnMut(&mut RestClock, &mut OwingWaits, &mut DrainRest) -> DrainTurn,
) -> u64 {
    let CloseDrain {
        waits,
        mut sleep_us,
        mut clock,
    } = drain;
    // The most a peer was given to be silent in from a turn on.
    let mut silence_us = 0;
    loop {
        let mut on = OwingWaits::new_static();
        let mut rest = DrainRest::default();
        let left_us = match turn(&mut clock, &mut on, &mut rest) {
            DrainTurn::Drained { read_us } => return read_us,
            DrainTurn::Owes { left_us } => left_us,
        };
        silence_us = silence_us.max(left_us);
        let parks = !rest.looks
            && on
                .iter()
                .all(|wait| !wait.room || waits.parks_for_room(wait.on, rest.apart));
        let most_us = if parks && !on.is_empty() {
            hears_within_us(silence_us)
        } else {
            CloseClock::TICK_US
        };
        let bound_us = left_us.min(most_us);
        #[cfg(wz_link_steps)]
        let bound_us = rest.step_us.map_or(bound_us, |us| bound_us.min(us));
        let came = if on.is_empty() {
            sleep_us.call(bound_us);
            false
        } else {
            waits.wait_ready(&mut on, bound_us) != 0
        };
        clock.rested(bound_us, came);
    }
}

wz_session_core::thin_fn_mut! {
    /// A sleep of the given microseconds, as a session's close drains its links with it.
    pub struct SleepUs: FnMut(us: u64);
}

/// What the end of a session drains its links' closes with ([`drain_closes`]): the
/// waits of its stack, a sleep in microseconds for a wait on links none of which names a
/// handle, and the close's clock.
pub struct CloseDrain<'a, W> {
    /// The waits of the session's stack.
    pub waits: &'a W,
    /// A sleep of the given microseconds.
    pub sleep_us: SleepUs<'a>,
    /// The clock the turns are read on, begun as the drain is.
    pub clock: RestClock,
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::rc::Rc;
    use alloc::vec;
    use core::cell::Cell;
    use core::mem::MaybeUninit;
    use core::sync::atomic::Ordering;
    use wz_session_core::face_table::FaceUp;
    use wz_session_core::link_life::{FaceLife, UnicastLink};

    use crate::ip_stack::OwnedHeapLink;
    use crate::link_cells::{CellOwner, CellRc, CellRef};
    use crate::session_drive::{
        BodyPlace, DynLink, HeapBody, InCell, KeepDial, LinkListener, Locator,
    };
    use crate::{ClockSource, CoopLocalSet, CoopRuntime};
    use wz_session_core::driver_loop::DriverOutcome;
    #[cfg(feature = "listen")]
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::transport_refusal::TransportRefusal;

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
        /// The crossing stated for the link's endpoint; `None` for the session's.
        #[cfg(all(feature = "listen", feature = "link-settings"))]
        crossing: Option<CrossingLinks>,
        ended: Rc<Cell<u32>>,
        /// How often the link was told it ends.
        told: Rc<Cell<u32>>,
        closed: Option<CloseReason>,
        /// How many transport messages the link's receive path has counted.
        #[cfg(feature = "resource-snapshot")]
        messages: Rc<Cell<u64>>,
        /// What the link counted, read as its totals (`counted_totals`).
        #[cfg(feature = "lifetime-counts")]
        counted: Rc<Cell<u64>>,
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

        #[cfg(all(feature = "listen", feature = "link-settings"))]
        fn crossing(&self) -> Option<CrossingLinks> {
            self.crossing
        }

        fn end(&self) {
            self.ended.set(self.ended.get() + 1);
        }

        fn told_end(&self) -> bool {
            self.told.get() != 0
        }

        fn tell_end(&self) {
            self.told.set(self.told.get() + 1);
        }

        fn close_reason(&self) -> Option<CloseReason> {
            self.closed
        }

        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            BuildMessageReading {
                messages: self.messages.get(),
                ..BuildMessageReading::empty()
            }
        }

        /// What the test's session says its link lost: as many frames as its count, twice as many
        /// messages (`counted_totals`).
        #[cfg(feature = "lifetime-counts")]
        fn link_loss(&self) -> Option<LinkLoss> {
            let counted = self.counted.get();
            Some(LinkLoss {
                frames: counted,
                messages_this_life: counted * 2,
                #[cfg(feature = "link-loss-detail")]
                framed_data_this_life: counted,
            })
        }
    }

    type TestLink = Link<TestWire>;

    /// What a test's face is made of: the number, the link and the life of its row, and what its
    /// links lost, which the test writes in the row as its face is put there. The rest of a
    /// test's row is empty: no session's half, no told mark, nothing of an engine's.
    trait Seed:
        PeerLink<
        MadeBy = OpenedLink<OwnedHeapLink>,
        Row = (),
        Told = (),
        Dial = Dial<Answer>,
        Replay = (),
        Facts = (),
        Ingress = (),
        Life = FaceLife,
        Up = FaceUp,
    >
    {
        /// The face's number, its link, its life and what its links lost.
        fn seed(self) -> Seeded<Self>;

        /// Make the face `self` in `row`, which holds it from then.
        fn seed_into(self, row: &mut PeerLocked<Self>) {
            let Seeded {
                id,
                link,
                life,
                lost,
            } = self.seed();
            row.id = id;
            row.life = FaceLife::from(life);
            row.link = link;
            row.lost = lost;
            row.held = true;
        }
    }

    /// What a test's face is made of in its row (`Seed::seed`).
    struct Seeded<S: PeerParts> {
        id: FaceId,
        link: Link<S::Placed, S::Made>,
        life: UnicastLink,
        lost: S::Lost,
    }

    /// Write at `at` a test's row holding `face`, or none.
    ///
    /// # Safety
    /// `at` is aligned and valid for writes of a row, and reached by nothing else.
    unsafe fn write_row<F: Seed>(at: *mut PeerLocked<F>, face: Option<F>) {
        let held = face.is_some();
        let Seeded {
            id,
            link,
            life,
            lost,
        } = match face {
            Some(face) => face.seed(),
            None => Seeded {
                id: 0,
                link: Link::Idle,
                life: idle_life(),
                lost: F::Lost::default(),
            },
        };
        // SAFETY: the caller's contract; each field is written once through a pointer to it.
        unsafe {
            core::ptr::addr_of_mut!((*at).id).write(id);
            core::ptr::addr_of_mut!((*at).life).write(FaceLife::from(life));
            core::ptr::addr_of_mut!((*at).row).write(());
            core::ptr::addr_of_mut!((*at).told).write(());
            core::ptr::addr_of_mut!((*at).up).write(FaceUp::default());
            core::ptr::addr_of_mut!((*at).held).write(held);
            ZeroOption::write_none(core::ptr::addr_of_mut!((*at).dial));
            core::ptr::addr_of_mut!((*at).link).write(link);
            core::ptr::addr_of_mut!((*at).replay).write(());
            core::ptr::addr_of_mut!((*at).facts).write(());
            core::ptr::addr_of_mut!((*at).ingress).write(());
            core::ptr::addr_of_mut!((*at).lost).write(lost);
        }
    }

    /// The face table of these tests: the session core's, its rows in memory the test leaks.
    type TestTable<F, const NP: usize = 8> =
        FaceTable<PeerLocked<F>, face_table::Strided<PeerLocked<F>>, NP>;

    /// The rows a test table holds beside one of its places.
    type TestBeside<'a, F, const NP: usize> = <TestTable<F, NP> as FacePlaces<F>>::Beside<'a>;

    /// A table of `places` places, the session holding each, the dial role's at the first holding
    /// `dial` and every other free of a face.
    fn table<F: Seed, const NP: usize>(dial: F, places: usize) -> TestTable<F, NP> {
        rows(Some(dial), places)
    }

    /// [`table`] of a session that dials nothing: every place free of a face, none a dial role's.
    fn taking<F: Seed, const NP: usize>(places: usize) -> TestTable<F, NP> {
        rows(None, places)
    }

    /// A table of `places` places, the session holding each: the first the dial role's, holding
    /// `dial`, where there is one, and every other free of a face.
    fn rows<F: Seed, const NP: usize>(dial: Option<F>, places: usize) -> TestTable<F, NP> {
        let leaked: &'static mut [MaybeUninit<PeerLocked<F>>] =
            Vec::leak((0..places).map(|_| MaybeUninit::uninit()).collect());
        // SAFETY: the places are a leaked array, each aligned for a row and a row's size apart,
        // reached by the table alone and never given back.
        let store: face_table::Strided<PeerLocked<F>> = unsafe {
            face_table::Strided::over(
                core::ptr::NonNull::from(leaked).cast::<u8>(),
                core::mem::size_of::<PeerLocked<F>>(),
                places,
            )
        };
        let mut table = FaceTable::over(store);
        let dials = dial.is_some();
        let mut dial = dial;
        for at in 0..places {
            let kind = if at == 0 && dials {
                face_table::FaceKind::Dial
            } else {
                face_table::FaceKind::Taken
            };
            let face = if at == 0 { dial.take() } else { None };
            // SAFETY: the maker writes the row whole.
            let made =
                unsafe { table.take(at, kind, |place, _| write_row(place.as_mut_ptr(), face)) };
            assert!(made.is_some(), "the table has the place");
        }
        table
    }

    /// A table whose first place no dial role's face holds, as a session's that dials nothing,
    /// gives that place as any other: free of a face it takes one, which is read as taken where a
    /// session opens ports, and is let go of once the face went. CONTROL: a table of a dial role
    /// gives its first place to no face and keeps the one it holds, read in the dial role's. Turned
    /// red by a place's number read for its face's role (`FacePlaces::role_at`, `vacant` or `free`
    /// asking `at == 0`).
    #[test]
    fn a_first_place_no_dial_role_holds_is_taken_and_let_go_of() {
        let face = |id| TestFace {
            life: idle_life(),
            id,
            link: Link::Idle,
        };
        let mut dials: TestTable<TestFace> = table(face(100), 2);
        assert!(FacePlaces::<TestFace>::vacant(&mut dials, 0).is_none());
        assert!(!FacePlaces::<TestFace>::free(&mut dials, 0));
        assert_eq!(
            FacePlaces::<TestFace>::role_at(&dials, 0),
            LinkRole::Dial,
            "CONTROL: the dial role's"
        );

        let mut takes: TestTable<TestFace> = taking(2);
        let row = FacePlaces::<TestFace>::vacant(&mut takes, 0).expect("the place is free");
        face(1).seed_into(row);
        row.held = true;
        assert_eq!(
            FacePlaces::<TestFace>::role_at(&takes, 0),
            if cfg!(feature = "listen") {
                LinkRole::Taken
            } else {
                LinkRole::Dial
            }
        );
        assert!(
            FacePlaces::<TestFace>::vacant(&mut takes, 0).is_none(),
            "a face holds it"
        );
        assert!(FacePlaces::<TestFace>::free(&mut takes, 0), "the face goes");
        assert!(FacePlaces::<TestFace>::vacant(&mut takes, 0).is_some());
    }

    /// Rows hold the waits they were reserved for with no growth, and a count no block can hold is
    /// refused. Turned red by rows reserved for fewer, or a refusal that ends the program.
    #[test]
    fn rows_for_waits_hold_what_they_were_reserved_for() {
        let list = WaitRows::reserved(3).expect("the test's heap");
        assert_eq!((list.len(), list.room()), (0, 3));
        let none = WaitRows::reserved(0).expect("no block to ask for");
        assert_eq!(none.room(), 0, "rows for no wait");
        assert!(WaitRows::reserved(usize::MAX).is_none());
    }

    /// A test's life of a face, which the test moves itself, with no census: a session's rows
    /// move their lives only with the census (`FaceLife::input`).
    trait TestLife {
        fn test_life(&mut self) -> &mut UnicastLink;
    }

    impl<K: PeerParts<Life = FaceLife>> TestLife for PeerLocked<K> {
        fn test_life(&mut self) -> &mut UnicastLink {
            self.life.unicast_mut()
        }
    }

    /// A supervisor over `links`, its ports kept in `ports`, made where the open makes one
    /// ([`LinkSupervisor::init_beside_links`]) and handed to the test.
    fn made_at_its_place<
        L: SessionLinks<N>,
        K: PeerLink<N, Pump = L::Pump, Dial = Dial<L::Dial>>,
        N: CountKind,
        S: SeqsGrow,
    >(
        links: L,
        #[cfg(feature = "listen")] ports: ListenRows<L::Listener, S>,
    ) -> LinkSupervisor<L, K, N, S> {
        let mut place = MaybeUninit::<LinkSupervisor<L, K, N, S>>::uninit();
        // SAFETY: the place is this frame's, aligned for a supervisor, reached by nothing else,
        // and read once written whole.
        unsafe {
            LinkSupervisor::links_at(place.as_mut_ptr()).write(links);
            LinkSupervisor::init_beside_links(
                place.as_mut_ptr(),
                #[cfg(feature = "listen")]
                ports,
            );
            place.assume_init()
        }
    }

    struct Supervised<L: SessionLinks, F: Seed = TestFace, const NP: usize = 8> {
        links: LinkSupervisor<L, F>,
        /// The reader's rows of waits, which each wait is put in.
        room: WaitRows,
        table: TestTable<F, NP>,
        /// The session's endpoints, none written: a dial these tests ask reaches an endpoint of
        /// no text.
        texts: EndpointTexts,
        /// The rows of the ports the last wait found ready that have not yet answered that they
        /// hold no connection, as the reader asks them in its pass (`LinkWait::port_row`).
        #[cfg(feature = "listen")]
        found: Vec<usize>,
    }

    impl<L, F, const NP: usize> Supervised<L, F, NP>
    where
        L: SessionLinks<Pump = OwnedHeapLink, Dial = Answer>,
        F: Seed + PeerLink<Pump = L::Pump>,
    {
        /// The faces, each link's wire read off its row.
        fn new(links: L, dial: F, places: usize, waits: usize) -> Option<Self> {
            Some(Self {
                links: made_at_its_place(
                    links,
                    #[cfg(feature = "listen")]
                    lent_ports(ENDPOINT_TEXT_ROWS),
                ),
                room: WaitRows::reserved(waits)?,
                table: table(dial, places),
                texts: lent_texts(0, 0),
                #[cfg(feature = "listen")]
                found: Vec::new(),
            })
        }

        fn places(&self) -> usize {
            FacePlaces::places(&self.table)
        }

        fn takes_faces(&self) -> bool {
            <TestTable<F, NP> as FacePlaces<F>>::TAKES
        }

        fn face(&self, at: usize) -> Option<&PeerLocked<F>> {
            FacePlaces::face(&self.table, at)
        }

        fn face_mut(&mut self, at: usize) -> Option<&mut PeerLocked<F>> {
            self.links.face_mut(&mut self.table, at)
        }

        fn faces(&self) -> impl Iterator<Item = &PeerLocked<F>> {
            self.table.placed().map(|(_, row)| row)
        }

        fn faces_mut(&mut self) -> impl Iterator<Item = &mut PeerLocked<F>> {
            self.links.faces_mut(&mut self.table).map(|(_, row)| row)
        }

        fn placed(&self) -> impl Iterator<Item = (usize, &PeerLocked<F>)> {
            self.table.placed()
        }

        fn record_mut(&mut self, at: usize) -> Option<&mut PeerLocked<F>> {
            FacePlaces::face_mut(&mut self.table, at)
        }

        fn split_record(
            &mut self,
            at: usize,
        ) -> Option<(&mut PeerLocked<F>, TestBeside<'_, F, NP>)> {
            FacePlaces::split_face(&mut self.table, at)
        }

        fn records_mut(&mut self) -> impl Iterator<Item = (usize, &mut PeerLocked<F>)> {
            FacePlaces::placed_mut(&mut self.table)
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

        /// Whether the reader asks a port at its next step: one the session asks at every step, or
        /// one the last wait found ready.
        fn ports_to_ask(&self) -> bool {
            #[cfg(feature = "listen")]
            if !self.found.is_empty() {
                return true;
            }
            self.links.ports_to_ask()
        }

        fn listens(&self) -> bool {
            self.links.listens()
        }

        #[cfg(feature = "listen")]
        fn listen(&mut self, at: Locator, endpoint: Option<usize>) -> Result<(), LinkOpenError> {
            self.links.listen(at, "", 0, endpoint)
        }

        /// Ask the port in row `at` for a connection as the reader does: as found ready while the
        /// last wait found it and it has not answered that it holds none.
        #[cfg(feature = "listen")]
        fn accept_at(&mut self, at: usize) -> Option<Accepted<OpenedLink<L::Pump>>> {
            let found = self.found.contains(&at);
            let accepted = self.links.accept_at(at, found, &mut InCell);
            if found && !matches!(accepted, Some(Accepted::Link(..))) {
                self.found.retain(|row| *row != at);
            }
            accepted
        }

        fn next_face_id(&self) -> FaceId {
            self.links.next_face_id()
        }

        fn advance_face_id(&mut self) {
            self.links.advance_face_id();
        }

        /// A dial of `endpoint` begun apart from any face: whether it was, or why not.
        fn begin_dial(&self, endpoint: &str) -> Result<(), Refusal> {
            let mut dial = Dial::named(DialNamed::default(), Begun::default());
            let over = DialOver::default();
            self.links
                .begin_dial(&mut dial, over, &texts_of(endpoint), &mut InCell)
                .map(drop)
        }

        /// The endpoint the life of the face at `at` dials, dialled for it.
        fn dial(&mut self, at: usize) -> LinkInput {
            let over = DialOver::default();
            self.links
                .dial(&mut self.table, at, over, &self.texts, &mut InCell)
        }

        fn place_face(&mut self, at: usize, face: F) -> Result<(), F> {
            match self.links.hold_place(&mut self.table, at) {
                Some(row) => {
                    face.seed_into(row);
                    Ok(())
                }
                None => Err(face),
            }
        }

        fn drop_face(&mut self, _: &(), at: usize) -> Option<FaceId> {
            self.links.drop_face(&mut self.table, at)
        }

        fn put_link(&mut self, at: usize, link: Link<F::Placed, F::Made>) {
            self.links.put_link(&mut self.table, at, link);
        }

        fn put_dial(&mut self, at: usize, dial: Dial<L::Dial>) {
            self.links.put_dial(&mut self.table, at, dial);
        }

        fn face_dial(&self, at: usize) -> Option<&Dial<L::Dial>> {
            self.links.face_dial(&self.table, at)
        }

        fn end_dial(&mut self, at: usize, row: usize) -> Option<EndpointAt> {
            self.links.end_dial(&mut self.table, at, row)
        }

        /// `begun`, under way, put in the face at `at` and asked there once.
        fn ask_dial(&mut self, at: usize, begun: Begun<L::Dial>) -> LinkInput {
            self.put_dial(at, Dial::named(DialNamed::default(), begun));
            self.answer_face_dial(&(), at)
                .unwrap_or(LinkInput::DialPending)
        }

        /// What the dial under way in the face at `at` came to, as the one reading of the face
        /// reads it (`LinkSupervisor::read_face`): `None` for a face that holds no dial, or one
        /// the network has not answered.
        fn answer_face_dial(&mut self, _: &(), at: usize) -> Option<LinkInput> {
            self.face_dial(at)?;
            let read = self
                .links
                .read_face(&mut self.table, at, 0, &self.texts, &mut InCell);
            matches!(read.input, LinkInput::DialMade | LinkInput::DialRefused).then_some(read.input)
        }

        /// Why the last endpoint the face at `at` tried came to no link, as its place keeps it.
        fn refusal(&self, at: usize) -> Option<TransportRefusal> {
            FacePlaces::face(&self.table, at).and_then(|row| row.up.refusal.as_ref().cloned())
        }

        fn establish(&mut self, at: usize) {
            assert!(FacePlaces::face(&self.table, at).is_some());
            self.links.establish();
        }

        #[cfg(feature = "listen")]
        fn node_is_held(&self, _: &(), zid: &[u8], id: FaceId) -> bool {
            self.links.node_is_held(&self.table, zid, id)
        }

        /// Whether a face's link holds input, as its handle reads it.
        fn holds_input(&self) -> bool {
            self.table
                .placed()
                .any(|(_, place)| place.link.wire().is_some_and(|wire| wire.holds_input()))
        }

        /// Whether a face's link owes its stack a write, as its handle reads it.
        #[cfg(wz_link_owes)]
        fn owes_write(&self) -> bool {
            self.table
                .placed()
                .any(|(_, place)| place.link.wire().is_some_and(|wire| wire.owes_write()))
        }

        fn read_face(&mut self, _: &(), at: usize, now_us: u64) -> FaceNews {
            self.links
                .read_face(&mut self.table, at, now_us, &self.texts, &mut InCell)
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
            let role = FacePlaces::<F>::role_at(&self.table, at);
            // A life that stands by holds no link, whose reading asks this alone.
            if role == LinkRole::Dial && phase == LinkPhase::Held {
                return self.links.read_stand_by(&self.table, id).unwrap_or(input);
            }
            self.links
                .read_node(&self.table, at, id, role, phase, LinkRead { input, over })
        }

        fn held_node(&self, _: &(), at: usize, id: FaceId) -> Option<SessionZid> {
            self.links.held_node(&self.table, at, id)
        }

        fn end_handshake(&mut self, at: usize, loss: Option<HandshakeLoss>) -> HandshakeEnd {
            self.links.end_handshake(&mut self.table, at, loss)
        }

        #[cfg(feature = "session-unicast-accept")]
        #[cfg(wz_link_owes)]
        fn owing_waits(&self) -> Option<OwingWaits> {
            self.links.owing_waits(&self.table, None)
        }

        /// The wait a read makes now, put in the reader's rows as a read puts it: the faces'
        /// entries, then the session's half, bounded at most at `most`. The bound, `None` for no
        /// wait; what it waits on is in `self.room`.
        fn idle_wait(
            &mut self,
            _: &(),
            most: u64,
            others: impl IntoIterator<Item = LinkWait>,
            beside: Option<LinkWait>,
        ) -> Option<u64> {
            self.wait_with(NoRowsLent, most, others, beside)
        }

        /// [`Self::idle_wait`], each face whose row `lent` holds passed over.
        fn wait_with(
            &mut self,
            lent: impl RowsLent,
            most: u64,
            others: impl IntoIterator<Item = LinkWait>,
            beside: Option<LinkWait>,
        ) -> Option<u64> {
            self.room.clear();
            let entries = self
                .links
                .wire_entries(WaitedFaces::beside(&self.table, lent));
            let (look, stack_us) = put_face_entries(&mut self.room, entries)?;
            let (session_look, session_us, _) = self.links.put_session_waits(
                &mut self.room,
                WaitedFaces::beside(&self.table, lent),
                others,
                beside.is_some(),
            );
            wait_bound(
                &mut self.room,
                lent,
                most.min(stack_us).min(session_us),
                look || session_look,
                beside,
            )
        }

        /// Keep the ports the wait in `self.room` found ready (its first `found`) to ask, and
        /// clear the rows for the next wait, as the reader does.
        fn waited(&mut self, found: usize) {
            #[cfg(feature = "listen")]
            {
                self.found = self.room[..found.min(self.room.len())]
                    .iter()
                    .filter_map(LinkWait::port_row)
                    .collect();
            }
            #[cfg(not(feature = "listen"))]
            let _ = found;
            self.room.clear();
        }

        /// The wait bounded at `bound` made with `waits`, then handed back: what a test of the
        /// ports a wait found makes.
        #[cfg(feature = "listen")]
        fn wait_found(&mut self, bound: Option<u64>, waits: &impl LinkWaits) {
            let found = wait_rows(waits, &mut self.room, bound, |_| panic!("no sleep"));
            self.waited(found);
        }

        fn end_dials_and_ports(&mut self) {
            self.links.end_dials_and_ports(&mut self.table);
        }

        /// The end as a session's reader ends its faces, on a stack whose waits find nothing and a
        /// clock that stands: a test whose links owe at their close drains them through
        /// [`Self::end_faces_draining`].
        fn end_faces(&mut self, _: &mut ()) {
            let mut sleep = |_: u64| {};
            let drain = CloseDrain {
                waits: &crate::session_drive::NoWaits,
                sleep_us: SleepUs::new(&mut sleep),
                clock: RestClock::begun_at(0, || None),
            };
            self.end(drain, || 0);
        }

        /// [`Self::end_faces`], draining the links' closes with `drain`.
        fn end_faces_draining<W: LinkWaits>(&mut self, drain: CloseDrain<'_, W>) -> u64 {
            self.end(drain, || 0)
        }

        /// The end as an engine makes it: every peer told and the closes drained, then each
        /// face's life closed, its link let go of and its place with it but the dial role's.
        /// These tests place links without driving the faces' lives through them, so each face
        /// is let go of whatever its life answers the close. The session's clock reads `now_us`.
        fn end<W: LinkWaits>(&mut self, drain: CloseDrain<'_, W>, now_us: impl Fn() -> u64) -> u64 {
            self.links.tell_end(&mut self.table);
            let read_by = drain_closes(drain, |clock, on, rest| {
                self.links.close_turn(
                    &self.table,
                    clock.at(now_us()),
                    on,
                    rest,
                    |_| false,
                    &WaitsForEach,
                )
            });
            for at in 0..FacePlaces::<F>::places(&self.table) {
                if let Some(face) = FacePlaces::<F>::face_mut(&mut self.table, at) {
                    let _ = face.test_life().input(LinkInput::Close, 0);
                }
                self.links.put_link(&mut self.table, at, Link::Idle);
                FacePlaces::<F>::let_go_place(&mut self.table, at);
            }
            read_by
        }

        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            self.links.message_reading(&self.table)
        }

        #[cfg(feature = "lifetime-counts")]
        fn link_totals(&self) -> LinkTotals {
            self.links.link_totals(&self.table)
        }
    }

    /// A face's link that lies in its record, whole: its session, the end that keeps the link's
    /// owner, and what the link answers of itself.
    struct TestWire<E = TaskEnd> {
        session: Session,
        end: Owning<E>,
        link: CellRef<dyn SessionDatagramLink>,
        input: Option<WaitOn>,
        room: Option<WaitOn>,
    }

    impl<E> TestWire<E> {
        /// The link as a lend of a place reaches one.
        fn lent(&self) -> LentLink<'_, Session> {
            LentLink {
                session: &self.session,
                facts: &*self.link,
            }
        }
    }

    impl<E> FaceSession for TestWire<E> {
        fn established(&self) -> bool {
            self.session.established()
        }

        fn node(&self) -> Option<SessionZid> {
            self.session.node()
        }

        #[cfg(feature = "listen")]
        fn dialled(&self) -> bool {
            self.session.dialled()
        }

        #[cfg(all(feature = "listen", feature = "transport-multilink"))]
        fn joins(&self) -> bool {
            self.session.joins()
        }

        #[cfg(all(feature = "listen", feature = "link-settings"))]
        fn crossing(&self) -> Option<CrossingLinks> {
            self.session.crossing()
        }

        fn end(&self) {
            self.session.end();
        }

        fn told_end(&self) -> bool {
            self.session.told_end()
        }

        fn tell_end(&self) {
            self.session.tell_end();
        }

        fn close_reason(&self) -> Option<CloseReason> {
            self.session.close_reason()
        }

        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            self.session.message_reading()
        }
    }

    impl<E: LinkEnd> FaceWire for TestWire<E> {
        fn finished(&self) -> bool {
            self.end.finished()
        }

        fn abort(&self) {
            self.end.abort();
        }

        fn holds_input(&self) -> bool {
            self.link.holds_input()
        }

        #[cfg(wz_link_owes)]
        fn owes_write(&self) -> bool {
            self.link.owes_write()
        }

        fn waits_for_buffer(&self) -> bool {
            super::waits_for_buffer(&*self.link)
        }

        fn input_wait(&self) -> Option<WaitOn> {
            self.input
        }

        fn room_wait(&self) -> Option<WaitOn> {
            self.room
        }

        #[cfg(wz_link_owes)]
        fn write_owed_now(&self) -> Result<(), LostCause> {
            self.lent().write_owed_now()
        }

        #[cfg(wz_link_owes)]
        fn read_ahead(&self, by: ReadBy<'_>) -> Option<bool> {
            self.link.read_ahead(by)
        }

        fn close_turn(&self, now_us: u64) -> CloseTurn {
            self.lent().close_turn(now_us)
        }

        #[cfg(wz_link_steps)]
        fn step_due_ms(&self) -> Option<u64> {
            self.lent().step_due_ms()
        }
    }

    impl<E> LinkCounts for TestWire<E> {
        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            self.session.message_reading()
        }

        #[cfg(feature = "link-loss-count")]
        fn link_loss(&self) -> Option<LinkLoss> {
            self.session.link_loss()
        }

        /// What the test's session says it counted: as many frames as its count, twice as many
        /// messages, and as many bytes sent.
        #[cfg(feature = "lifetime-counts")]
        fn link_totals(&self) -> Option<LinkTotals> {
            Some(counted_totals(self.session.counted.get()))
        }
    }

    /// A record that holds its link keeps the link itself as its placed link.
    impl<E: LinkEnd> PlacedWire for TestWire<E> {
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

        #[cfg(all(feature = "listen", feature = "link-settings"))]
        fn crossing(&self) -> Option<CrossingLinks> {
            (**self).crossing()
        }

        fn end(&self) {
            (**self).end();
        }

        fn told_end(&self) -> bool {
            (**self).told_end()
        }

        fn tell_end(&self) {
            (**self).tell_end();
        }

        fn close_reason(&self) -> Option<CloseReason> {
            (**self).close_reason()
        }

        fn closed_by_peer(&self) -> bool {
            (**self).closed_by_peer()
        }

        fn refused_answer(&self) -> bool {
            (**self).refused_answer()
        }

        fn answers_anew(&self) -> bool {
            (**self).answers_anew()
        }

        fn end_cause(&self) -> wz_session_core::link::LinkCause {
            (**self).end_cause()
        }

        fn closed_whole(&self) -> bool {
            (**self).closed_whole()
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

        fn over(&self) -> bool {
            (**self).over()
        }

        fn holds_input(&self) -> bool {
            (**self).holds_input()
        }

        #[cfg(wz_link_owes)]
        fn owes_write(&self) -> bool {
            (**self).owes_write()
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

        #[cfg(wz_link_steps)]
        fn step_due_ms(&self) -> Option<u64> {
            (**self).step_due_ms()
        }

        #[cfg(wz_link_owes)]
        fn write_owed_now(&self) -> Result<(), LostCause> {
            (**self).write_owed_now()
        }

        #[cfg(wz_link_owes)]
        fn read_ahead(&self, by: ReadBy<'_>) -> Option<bool> {
            (**self).read_ahead(by)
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
            open_counts: wz_session_core::link_life::OpenCounts::APART,
            // The session dials the dial role's endpoints alone again.
            redial_ms: core::num::NonZeroU64::new(5).filter(|_| role == LinkRole::Dial),
            dial_look_ms: DIAL_LOOK_MS,
            open_retry,
            pace: wz_session_core::link_life::PaceRule::PICO,
            reconnect: wz_session_core::link_life::Reconnect::AT_ONCE,
            holds_retried_endpoint: false,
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
        faces.face_mut(0).expect("the dial role's face").life = FaceLife::from(life);
    }

    impl PeerParts for TestFace {
        type Row = ();
        type Told = ();
        type Placed = TestWire;
        type Made = core::convert::Infallible;
        type Dial = Dial<Answer>;
        type Replay = ();
        type Facts = ();
        type Ingress = ();
        type Lost = ();
        type Slot = ();
        type Words = ();
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = ();
        type Common = ();
        type Life = wz_session_core::link_life::FaceLife;
        type Up = wz_session_core::face_table::FaceUp;
    }

    impl PeerLink for TestFace {
        type Pump = OwnedHeapLink;
        type MadeBy = OpenedLink<OwnedHeapLink>;

        fn hold_made(_: &mut PeerLocked<Self>, _: Self::MadeBy) {}
    }

    impl Seed for TestFace {
        fn seed(self) -> Seeded<Self> {
            Seeded {
                id: self.id,
                link: self.link,
                life: self.life,
                lost: (),
            }
        }
    }

    /// A link that reads nothing, holding input or not.
    struct Quiet {
        holds: bool,
    }

    impl SessionDatagramLink for Quiet {
        fn service(&self) {}

        fn next_unit(&self) -> Option<crate::session_drive::HeldUnit> {
            None
        }

        fn unit_over(
            &self,
            _unit: crate::session_drive::HeldUnit,
            _after: crate::session_drive::AfterUnit,
        ) -> bool {
            false
        }

        fn holds_input(&self) -> bool {
            self.holds
        }
    }

    /// A network that opens nothing: the dials of these tests are made by hand.
    struct Net;

    impl SessionLinks for Net {
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = Busy;
        type Waits = crate::session_drive::NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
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
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = Empty;
        type Waits = crate::session_drive::NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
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
    impl LinkListener<HeapBody> for Empty {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept_in(&self, _: &mut dyn BodyPlace<HeapBody>) -> Taken {
            self.0.set(self.0.get() + 1);
            Taken::Nothing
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
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = Late;
        type Waits = crate::session_drive::NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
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
    impl LinkListener<HeapBody> for Late {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept_in(&self, _: &mut dyn BodyPlace<HeapBody>) -> Taken {
            self.0.set(self.0.get() + 1);
            Taken::Nothing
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

    impl LinkListener<HeapBody> for Busy {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([0, 0, 0, 0], 7447)))
        }

        // Named in full: this port is a test's under every build, `Taken` is imported only where a
        // session listens.
        fn accept_in(&self, _: &mut dyn BodyPlace<HeapBody>) -> crate::stream_link::Taken {
            crate::stream_link::Taken::Nothing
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

    impl PendingDial<HeapBody> for Answer {
        fn poll_in(
            &mut self,
            place: &mut dyn BodyPlace<HeapBody>,
        ) -> Option<Result<(), LinkOpenError>> {
            if let Some(asks) = &self.1 {
                asks.set(asks.get() + 1);
            }
            Some(match self.0.take()? {
                Ok(opened) => HeapBody::write_opened(place, opened),
                Err(why) => Err(why),
            })
        }

        /// Named to a wait only by a dial given a count.
        fn answer_wait(&self) -> Option<LinkWait> {
            self.1.as_ref().map(|_| LinkWait::input(WaitOn::Socket(5)))
        }

        const NAMES_ANSWER: bool = true;
    }

    /// A read's wait names the answer of a dial under way, and looks for none in a table of the
    /// dial role's face alone whose input is in the wait already, its link being placed.
    /// CONTROL: a table that takes other faces looks whatever the wait holds, as another face's
    /// link is what is there. Turned red by a dial looked for at each wait of a placed link, or
    /// one left out of a wait that holds nothing (`LinkSupervisor::put_session_waits`).
    #[test]
    fn a_wait_looks_for_a_dial_only_where_one_can_be() {
        fn waited<const NP: usize>(faces: usize) -> [usize; 2] {
            let mut faces = supervisor_of::<NP>(Link::Idle, faces);
            faces.put_dial(0, Dial::new(Answer(None, Some(Rc::new(Cell::new(0))))));
            let mut room = WaitRows::reserved(3).expect("the heap has room");
            [(); 2].map(|()| {
                let dials = WaitedFaces::every(&faces.table);
                let _ = faces.links.put_session_waits(&mut room, dials, [], false);
                room.len()
            })
        }
        assert_eq!(waited::<1>(1), [1, 1], "the entry there is the face's own");
        assert_eq!(waited::<2>(2), [1, 2], "CONTROL: it may be another face's");
    }

    /// A read's wait told whether a dial under way names its answer, a dial whose row is lent to
    /// another read's step among them though the wait holds no entry of it: entries put meanwhile
    /// are not the ones a wait after the row came back keeps. CONTROL: the row not lent has its
    /// entry, and a face with no dial names none. Turned red by a lent row passed over before its
    /// dial is asked (`LinkSupervisor::dial_answers`).
    #[test]
    fn a_wait_is_told_of_the_dial_of_a_row_it_leaves_out() {
        let waited = |dials: bool, lent: [u64; 1]| {
            let mut faces = supervisor_of::<2>(Link::Idle, 2);
            if dials {
                faces.put_dial(0, Dial::new(Answer(None, Some(Rc::new(Cell::new(0))))));
            }
            let mut room = WaitRows::reserved(3).expect("the heap has room");
            let rows = WaitedFaces::beside(&faces.table, LentRows::of(&lent));
            let (_, _, dialling) = faces.links.put_session_waits(&mut room, rows, [], false);
            (dialling, room.len())
        };
        assert_eq!(waited(true, [0]), (true, 1), "CONTROL: its answer is put");
        assert_eq!(waited(true, [1]), (true, 0), "lent: told, and left out");
        assert_eq!(waited(false, [0]), (false, 0), "CONTROL: nothing dials");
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
        let mut texts = lent_texts(2, 1);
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

    /// An endpoint the session dials names a locator by its text before the configuration, the
    /// locator's own configuration aside too; one it does not dial, or dials on another port or
    /// protocol, names none, and a session that dials nothing names none. Turned red by a compare
    /// that reads the configuration, or one that reads past the last endpoint.
    #[test]
    fn an_endpoint_the_session_dials_names_its_locator_without_the_configuration() {
        let mut texts = lent_texts(2, 0);
        assert!(!texts.dials_locator("tcp/10.0.0.1:7447"), "nothing dialled");
        assert_eq!(texts.write_dial("tcp/10.0.0.1:7447#iface=lo"), Ok(0));
        assert_eq!(texts.write_dial("udp/10.0.0.2:7447"), Ok(1));
        assert!(texts.dials_locator("tcp/10.0.0.1:7447"));
        assert!(texts.dials_locator("tcp/10.0.0.1:7447#iface=eth0"));
        assert!(texts.dials_locator("udp/10.0.0.2:7447"));
        assert!(
            !texts.dials_locator("tcp/10.0.0.2:7447"),
            "another protocol"
        );
        assert!(!texts.dials_locator("tcp/10.0.0.1:7448"), "another port");
        assert!(!texts.dials_locator(""), "no locator");
    }

    /// A text made in its row is what the row holds, and a refusal of its making gives the row
    /// back, so the next text takes it. Turned red by a row left held after its text was refused,
    /// or a text made somewhere other than the row the table reads.
    #[test]
    fn a_text_made_in_its_row_is_the_row_s_and_a_refused_one_gives_the_row_back() {
        let mut texts = lent_texts(1, 0);
        assert_eq!(
            texts.write_made(EndpointRole::Dial, &mut |_| Err(
                EndpointTextRefused::TooLong { len: 300 }
            )),
            Err(EndpointTextRefused::TooLong { len: 300 })
        );
        assert_eq!(texts.dials(), 0, "the refused text's row is given back");
        assert_eq!(
            texts.write_made(EndpointRole::Dial, &mut |row| {
                push_text(row, "tcp/10.0.0.1:7447").map_err(|_| EndpointTextRefused::Full)
            }),
            Ok(0)
        );
        assert_eq!(texts.dial_text(0), "tcp/10.0.0.1:7447");
        assert_eq!(
            texts.write_dial("tcp/10.0.0.2:7447"),
            Err(EndpointTextRefused::Full)
        );
    }

    /// A text past a row's room is refused as too long before a row is taken, whether or not a
    /// row is free. Turned red by a write that asks for a row first.
    #[test]
    fn a_text_past_a_row_is_refused_as_too_long_before_a_row_is_taken() {
        let long = "t".repeat(caps::MAX_LOCATOR_LEN + 1);
        let mut texts = lent_texts(0, 0);
        assert_eq!(
            texts.write_dial(&long),
            Err(EndpointTextRefused::TooLong { len: long.len() }),
            "no row is free, and the text is refused for its length"
        );
    }

    /// The session's endpoints of a named dial: `endpoint` in the first row.
    fn texts_of(endpoint: &str) -> EndpointTexts {
        let mut texts = lent_texts(1, 0);
        assert_eq!(texts.write_dial(endpoint), Ok(0));
        texts
    }

    /// `dial`, a dial of the session's first endpoint [`NAMED`] over `hosts`, asked once.
    fn answered(
        dial: &mut Dial<Answer>,
        hosts: &Hosts,
    ) -> DialAnswer<OpenedLink<OwnedHeapLink>, Refusal> {
        dial.step_on::<OneTask, Hosts, Lent, InCell>(
            hosts,
            &mut InCell,
            0,
            &texts_of(NAMED),
            None,
            || false,
        )
    }

    impl SessionLinks for Hosts {
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = crate::session_drive::NoListener<HeapBody>;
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

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn begin_initiator_for(
            &self,
            to: Locator,
            peer: crate::stream_link::DialPeer<'_>,
            keep: impl KeepDial<Answer>,
            place: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            self.peers.borrow_mut().push(peer.endpoint().into());
            self.rows.borrow_mut().push(peer.row());
            self.begin_initiator_in(to, keep, place)
        }

        fn begin_initiator_in(
            &self,
            to: Locator,
            keep: impl KeepDial<Answer>,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            let at = to.as_ip().expect("an IP locator").at;
            self.dialled.borrow_mut().push(at);
            let says = self
                .says
                .iter()
                .find(|(answered, _)| answered.ip() == at.ip())
                .map(|(_, says)| *says);
            match says {
                Some(Says::Refused) => keep.keep(Answer(Some(Err(LinkOpenError::Refused)), None)),
                Some(Says::UnderWay) => keep.keep(Answer(None, None)),
                Some(Says::RefusedAtOnce) | None => return Err(LinkOpenError::Unsupported),
            }
            Ok(())
        }
    }

    /// A named host's dial begun on `hosts` (`crate::dial::begin`): its first address the
    /// network begins, and the rest; or why none began.
    fn named_dial(hosts: &Hosts) -> Result<Dial<Answer>, Refusal> {
        begin_on(hosts, DialPeer::of(NAMED)).map(|begun| Dial::named(DialNamed::default(), begun))
    }

    /// A dial of `peer` begun on `hosts` (`crate::dial::begin`), whose every dial is under way
    /// as it begins; or why none began.
    fn begin_on(hosts: &Hosts, peer: DialPeer<'_>) -> Result<Begun<Answer>, Refusal> {
        let mut begun = Begun::default();
        let mut place = MaybeUninit::uninit();
        let over = DialOver::default();
        crate::dial::begin::<OneTask, Hosts>(peer, hosts, &mut begun, over, &mut place)?;
        assert!(
            begun.pending.is_some(),
            "a dial of these hosts is under way as it begins"
        );
        Ok(begun)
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
    /// is left, or by an address dialled out of its order or twice (`crate::dial::step`).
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
        assert_eq!(dial.begun.walk.left(), 0);

        let hosts = Hosts::new(&[(v6, Says::RefusedAtOnce), (v4, Says::UnderWay)]);
        let Ok(mut dial) = named_dial(&hosts) else {
            panic!("the second address is begun");
        };
        assert!(answered(&mut dial, &hosts).is_none());
        assert_eq!(*hosts.dialled.borrow(), vec![v6, v4], "each address once");
    }

    /// An address that does not answer in its time is passed over for the host's next, which is
    /// given the time the first was; the last address's time is the dial's own, which its face's
    /// life gives up. Turned red by a dial given up at its first address while another is left
    /// (`LinkSupervisor::step_dial`), or by a next address timed from the first
    /// (`UnicastLink::dial_passed`).
    #[test]
    fn an_address_that_does_not_answer_in_its_time_passes_to_the_next() {
        let (v6, v4) = loopbacks();
        let hosts = Hosts::new(&[(v6, Says::UnderWay), (v4, Says::UnderWay)]);
        let Ok(begun) = begin_on(&hosts, DialPeer::of(NAMED)) else {
            panic!("the first address is begun");
        };
        let face = TestFace {
            id: 100,
            link: Link::Idle,
            life: life_in(&[LinkInput::Open]),
        };
        let mut faces: Supervised<Hosts, TestFace> =
            Supervised::new(hosts, face, 1, 2).expect("the heap holds two waits");
        assert_eq!(faces.ask_dial(0, begun), LinkInput::DialPending);
        let deadline = |faces: &mut Supervised<Hosts, TestFace>| {
            let face = faces.face_mut(0).expect("the dial role's face");
            face.test_life().dial_deadline()
        };
        let face = faces.face_mut(0).expect("the dial role's face");
        face.test_life().input(LinkInput::DialPending, 0);
        let first = deadline(&mut faces).expect("a dial under way");

        assert_eq!(faces.read_face(&(), 0, first - 1).input, LinkInput::Tick);
        assert_eq!(*faces.links.links().dialled.borrow(), vec![v6]);
        assert_eq!(faces.read_face(&(), 0, first).input, LinkInput::Tick);
        assert_eq!(*faces.links.links().dialled.borrow(), vec![v6, v4]);
        assert_eq!(
            deadline(&mut faces),
            Some(first * 2),
            "the next address has the time the first had"
        );
        assert_eq!(faces.read_face(&(), 0, first * 2).input, LinkInput::Tick);
        assert_eq!(*faces.links.links().dialled.borrow(), vec![v6, v4]);
        let face = faces.face_mut(0).expect("the dial role's face");
        let over = face.test_life().input(LinkInput::Tick, first * 2);
        assert_eq!(over.gives_up_dial(), Some(0), "the last address's time");
    }

    /// The ask a dial's beginning makes counts no address's time: the life counts it from that
    /// ask's report, and what its row says before is another dial's. Turned red by a first ask that
    /// reads the row's deadline (`LinkSupervisor::dial`), which would pass over an address just
    /// begun.
    #[test]
    fn a_dial_just_begun_is_not_late_by_the_time_of_the_one_before() {
        let (v6, v4) = loopbacks();
        let hosts = Hosts::new(&[(v6, Says::UnderWay), (v4, Says::UnderWay)]);
        let face = TestFace {
            id: 100,
            link: Link::Idle,
            life: life_in(&[LinkInput::Open]),
        };
        let mut faces: Supervised<Hosts, TestFace> =
            Supervised::new(hosts, face, 1, 2).expect("the heap holds two waits");
        faces.texts = texts_of(NAMED);
        let life = faces.face_mut(0).expect("the dial role's face").test_life();
        life.input(LinkInput::DialPending, 0);
        life.hold_dial_until(0);
        assert_eq!(life.dial_deadline(), Some(0), "CONTROL: the time is over");
        assert_eq!(faces.dial(0), LinkInput::DialPending);
        assert_eq!(*faces.links.links().dialled.borrow(), vec![v6]);
        assert_eq!(faces.read_face(&(), 0, 0).input, LinkInput::Tick);
        assert_eq!(
            *faces.links.links().dialled.borrow(),
            vec![v6, v4],
            "a read of the face counts it"
        );
    }

    /// Every address of a host is begun as an address of the endpoint dialled, the one a refusal
    /// under way passes to as the first, so a secure channel checks each by the name written and
    /// makes it of that endpoint's material: the endpoint is read from the session's row the dial
    /// reaches, and named by that row, though another row holds the same text. Turned red by an
    /// address begun with no endpoint (`SessionLinks::begin_initiator` called by
    /// `crate::dial::walk_on`), or by a next address begun
    /// as another row's.
    #[test]
    fn every_address_of_a_host_is_dialled_as_its_endpoint() {
        const TLS: &str = "tls/router.example:7447";
        let (v6, v4) = loopbacks();
        let hosts = Hosts::new(&[(v6, Says::Refused), (v4, Says::UnderWay)]);
        let begun = begin_on(&hosts, DialPeer::in_row(TLS, 1));
        let Ok(begun) = begun else {
            panic!("the first address is begun");
        };
        let mut dial = Dial::named(DialNamed::default(), begun);
        let mut texts = lent_texts(2, 0);
        assert_eq!(texts.write_dial(TLS), Ok(0));
        assert_eq!(texts.write_dial(TLS), Ok(1));
        assert!(dial
            .step_on::<OneTask, Hosts, Lent, InCell>(&hosts, &mut InCell, 1, &texts, None, || false)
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
            Some(Err(Refusal::Link(LinkOpenError::Refused)))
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
        use wz_session_core::link::{LinkCause, LinkCauseKind};
        use wz_session_core::transport_refusal::DialRefused;

        let (_, v4) = loopbacks();
        let hosts = Hosts::new(&[(v4, Says::UnderWay)]);
        let Ok(begun) = begin_on(&hosts, DialPeer::of("tcp/127.0.0.1:7447")) else {
            panic!("an address is dialled");
        };
        assert_eq!(begun.walk.left(), 0, "an address has none to pass to");
        assert!(
            begun.pending.is_some_and(|dial| dial.0.is_none()),
            "under way at the address"
        );
        assert_eq!(*hosts.dialled.borrow(), vec![v4]);

        let nowhere = Hosts::new(&[]);
        // The refusal alone in a build that tells no cause (`LinkOpenError::told_by`).
        let not_found =
            LinkOpenError::Refused.told_by(|| LinkCause::new(LinkCauseKind::NameNotFound, 0));
        assert_eq!(named_dial(&nowhere).err(), Some(Refusal::Link(not_found)));
        assert!(nowhere.dialled.borrow().is_empty());

        let hosts = Hosts::new(&[(v4, Says::UnderWay)]);
        let tls = begin_on(&hosts, DialPeer::of("tls/router.example:7447"));
        assert!(tls.is_ok(), "a tls/ host is dialled");
        assert_eq!(*hosts.dialled.borrow(), vec![v4]);
        assert_eq!(*hosts.peers.borrow(), ["tls/router.example:7447"]);

        let faces = supervisor(Link::Idle, 1);
        assert_eq!(
            faces.begin_dial("tcp/router.example:7447").err(),
            Some(Refusal::Locator(DialRefused::NoResolver))
        );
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
            #[cfg(all(feature = "listen", feature = "link-settings"))]
            crossing: None,
            ended: Rc::new(Cell::new(0)),
            told: Rc::new(Cell::new(0)),
            closed: None,
            #[cfg(feature = "resource-snapshot")]
            messages: Rc::new(Cell::new(0)),
            #[cfg(feature = "lifetime-counts")]
            counted: Rc::new(Cell::new(0)),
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

        fn next_unit(&self) -> Option<crate::session_drive::HeldUnit> {
            None
        }

        fn unit_over(
            &self,
            _unit: crate::session_drive::HeldUnit,
            _after: crate::session_drive::AfterUnit,
        ) -> bool {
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
    /// turn, told nothing. Turned red by a turn that drains a link it has not told
    /// (`LentLink::close_turn`), which ends the stream with no Close.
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

    /// The end of a link whose session runs as a task of the session's set: the task's handle.
    type TaskEnd = crate::CoopLocalJoinHandle<DriverOutcome>;

    impl LinkEnd for TaskEnd {
        fn finished(&self) -> bool {
            self.is_finished()
        }

        fn abort(&self) {
            crate::CoopLocalJoinHandle::abort(self);
        }
    }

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
        TestWire {
            session,
            end,
            link: read,
            input: input_wait,
            room: room_wait,
        }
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

    /// A link read behind the table of its facts answers as the link whether it is handed over as
    /// the stack's own type, as a closed set keeps it, or behind the link's table, as an open set
    /// keeps it. Turned red by a table of the facts built over anything but the link
    /// (`DynLink::ref_into_facts`): its answer would be the provided one, no write owed.
    #[cfg(wz_link_owes)]
    #[test]
    fn a_links_facts_are_the_links_as_its_own_type_or_behind_the_table() {
        fn facts<L: SessionDatagramLink + 'static>(
            link: L,
        ) -> (Owning<()>, [CellRef<dyn LinkReadiness>; 2]) {
            let (owner, own) = owning(link, ());
            let table = <L as DynLink>::ref_into_dyn(own);
            let (own, table) = (
                <L as DynLink>::ref_into_facts(own),
                <dyn SessionDatagramLink>::ref_into_facts(table),
            );
            (owner, [own, table])
        }
        for owes in [false, true] {
            let (_owner, facts) = facts(Waited {
                on: WaitOn::Socket(3),
                owes,
                ahead: Some(false),
            });
            for link in facts {
                assert_eq!(
                    link.fact_owes_write_if_free(),
                    Some(owes),
                    "its send half free"
                );
            }
        }
    }

    /// A write of what a link owes writes the link before its session offers the batches its
    /// conduits keep behind it. Turned red by an offer made first (`LentLink::write_owed_now`):
    /// the batches would find the link as full as it was.
    #[cfg(wz_link_owes)]
    #[test]
    fn a_links_owed_write_goes_before_its_sessions_kept_batches() {
        type Order = Rc<core::cell::RefCell<alloc::vec::Vec<&'static str>>>;

        struct Keeping(Order);

        impl FaceSession for Keeping {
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

            fn end(&self) {}

            fn tell_end(&self) {}

            fn close_reason(&self) -> Option<CloseReason> {
                None
            }

            #[cfg(feature = "resource-snapshot")]
            fn message_reading(&self) -> BuildMessageReading {
                BuildMessageReading::empty()
            }

            fn offer_kept(&self) {
                self.0.borrow_mut().push("the session's batches");
            }
        }

        struct Writing(Order);

        impl SessionDatagramLink for Writing {
            fn service(&self) {}

            fn next_unit(&self) -> Option<crate::session_drive::HeldUnit> {
                None
            }

            fn unit_over(
                &self,
                _unit: crate::session_drive::HeldUnit,
                _after: crate::session_drive::AfterUnit,
            ) -> bool {
                false
            }

            #[cfg(wz_link_owes)]
            fn write_owed_now(&self) -> Result<(), LostCause> {
                self.0.borrow_mut().push("the link's write");
                Ok(())
            }
        }

        let order = Order::default();
        let link = LentLink {
            session: &Keeping(Rc::clone(&order)),
            facts: &Writing(Rc::clone(&order)),
        };
        assert_eq!(link.write_owed_now(), Ok(()));
        assert_eq!(
            *order.borrow(),
            ["the link's write", "the session's batches"]
        );
    }

    /// A link its owner waits on by `on`, owing its stack a write when `owes`.
    struct Waited {
        on: WaitOn,
        #[cfg_attr(
            not(wz_link_owes),
            allow(
                dead_code,
                reason = "a link whose writes end in their call is asked for none"
            )
        )]
        owes: bool,
        /// What it answers a send that reads it ahead of a wait.
        #[cfg_attr(
            not(wz_link_owes),
            allow(
                dead_code,
                reason = "a link whose writes end in their call is asked for none"
            )
        )]
        ahead: Option<bool>,
    }

    impl SessionDatagramLink for Waited {
        fn service(&self) {}

        fn next_unit(&self) -> Option<crate::session_drive::HeldUnit> {
            None
        }

        fn unit_over(
            &self,
            _unit: crate::session_drive::HeldUnit,
            _after: crate::session_drive::AfterUnit,
        ) -> bool {
            false
        }

        #[cfg(wz_link_owes)]
        fn owes_write(&self) -> bool {
            self.owes
        }

        #[cfg(wz_link_owes)]
        fn read_ahead(&self, _by: ReadBy<'_>) -> Option<bool> {
            self.ahead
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

        fn next_unit(&self) -> Option<crate::session_drive::HeldUnit> {
            None
        }

        fn unit_over(
            &self,
            _unit: crate::session_drive::HeldUnit,
            _after: crate::session_drive::AfterUnit,
        ) -> bool {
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
    /// due now makes no wait at all (no bound), so the read steps every face, as for a
    /// link that holds input: what another user of the socket took off the port waits in the
    /// stack, where a look at the port finds nothing. Turned red by a wait that reads no link's
    /// timer (`FaceWire::step_due_ms` unread in `put_face_entries`, or its bound dropped by the read), one that lets a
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
            let wait = faces.wait_with(LentRows::of(&[0]), 10_000, core::iter::empty(), None);
            assert_eq!(wait, bound, "a timer due in {due_ms:?}");
            match bound {
                Some(_) => assert_eq!(
                    faces.room,
                    [LinkWait::input(WaitOn::Socket(3)).of_face(0)],
                    "a timer due in {due_ms:?}"
                ),
                None => assert!(faces.room.is_empty(), "a stack due now makes no wait"),
            }
            faces.waited(0);
        }
    }

    /// A network whose ports are each waited on by `Socket(9)`, hold no connection, and have a
    /// timer of their own due in what `.0` holds.
    #[cfg(all(feature = "listen", feature = "quic", not(feature = "session-slot")))]
    struct TimedPorts(Rc<Cell<Option<u64>>>);

    #[cfg(all(feature = "listen", feature = "quic", not(feature = "session-slot")))]
    impl SessionLinks for TimedPorts {
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = TimedPort;
        type Waits = crate::session_drive::NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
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
    impl LinkListener<HeapBody> for TimedPort {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept_in(&self, _: &mut dyn BodyPlace<HeapBody>) -> Taken {
            Taken::Nothing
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
    /// port's timer (`LinkListener::step_due_ms` unread in `LinkSupervisor::put_session_waits`), or one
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
            let wait = faces.idle_wait(&(), 10_000, [], None);
            assert_eq!(wait, Some(bound), "a timer due in {due_ms:?}");
            assert_eq!(
                faces.room,
                [LinkWait::port(WaitOn::Socket(9), 0, false)],
                "a timer due in {due_ms:?}"
            );
            faces.waited(0);
        }
    }

    /// A network whose ports count in `.0` each waker they are given
    /// (`LinkListener::wake_on_progress`), waking it once as they take it, and which counts in
    /// `.1` the wakers its dials were given (`SessionLinks::wake_on_progress`).
    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    struct WakingPorts(Rc<Cell<u32>>, Cell<u32>);

    #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
    impl SessionLinks for WakingPorts {
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = WakingPort;
        type Waits = crate::session_drive::NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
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
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = WorkingPort;
        type Waits = crate::session_drive::NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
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
    impl LinkListener<HeapBody> for WorkingPort {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept_in(&self, _: &mut dyn BodyPlace<HeapBody>) -> Taken {
            if self.1 {
                self.0.set(true);
            }
            Taken::Nothing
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
    /// input alone (`LinkSupervisor::put_session_waits` reading no `LinkListener::waits_for_room`).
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
            let wait = faces.idle_wait(&(), 10_000, [], None);
            assert_eq!(
                faces.room,
                [LinkWait::port(WaitOn::Socket(9), 0, false)],
                "CONTROL: nothing under way, input alone"
            );
            faces.wait_found(wait, &crate::session_drive::NoWaits);
            assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
            assert!(faces.idle_wait(&(), 10_000, [], None).is_some());
            let expected = LinkWait::port(WaitOn::Socket(9), 0, starts);
            assert_eq!(
                faces.room,
                [expected],
                "work under way waits for room too: {starts}"
            );
            faces.waited(0);
        }
    }

    /// A port whose accept, asked once a wait found it ready, set work of its own under way is
    /// asked at every step from then on, before any wait reads it again: what the work waits for
    /// is no wait the port named, and a wait on the seat written before names none. CONTROL: a port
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
            let wait = faces.idle_wait(&(), 10_000, [], None);
            faces.wait_found(wait, &crate::session_drive::NoWaits);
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
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = DormantPort;
        type Waits = crate::session_drive::NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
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
    impl LinkListener<HeapBody> for DormantPort {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept_in(&self, _: &mut dyn BodyPlace<HeapBody>) -> Taken {
            self.0.set(self.0.get() + 1);
            Taken::Nothing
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
    /// (`ports_to_ask`), or that bounds the wait at a look (`LinkSupervisor::put_session_waits`), and by one that sleeps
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
            let wait = faces.idle_wait(&(), 10_000, [], Some(wake));
            let us = wait.filter(|_| faces.room == [wake]);
            faces.waited(0);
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
    impl LinkListener<HeapBody> for WakingPort {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept_in(&self, _: &mut dyn BodyPlace<HeapBody>) -> Taken {
            Taken::Nothing
        }

        fn wake_on_progress(&self, waker: &core::task::Waker) {
            self.0.set(self.0.get() + 1);
            waker.wake_by_ref();
        }
    }

    /// A waker that counts its wakes.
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
        let ahead = Some(false);
        wire_over(session(true, None), task, Waited { on, owes, ahead })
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
        /// Whether its stack is owed a write, or the rest of a frame stands first in it where
        /// writes end in their call.
        owes: bool,
        finished: bool,
        aborted: Rc<Cell<u32>>,
        /// The ends the link was told, counted by whichever thread tells one.
        ended: alloc::sync::Arc<core::sync::atomic::AtomicU32>,
        /// How often it was told it ends and was left to be read, counted likewise.
        told: Ended,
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

        fn tell_end(&self) {
            self.told.fetch_add(1, Ordering::SeqCst);
        }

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

        #[cfg(wz_link_owes)]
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

        #[cfg(wz_link_owes)]
        fn write_owed_now(&self) -> Result<(), LostCause> {
            Ok(())
        }

        // Its parts owe nothing at its close.
        fn close_turn(&self, _now_us: u64) -> CloseTurn {
            CloseTurn::Ended
        }
    }

    /// What the parts that hold the wire answer of its link.
    impl LinkReadiness for ApartWire {
        #[cfg(wz_link_owes)]
        fn fact_owes_write_if_free(&self) -> Option<bool> {
            Some(self.owes)
        }

        #[cfg(wz_link_owes)]
        fn fact_write_owed_now(&self) -> Result<(), LostCause> {
            Ok(())
        }

        /// Input is worth a wait where it holds some.
        #[cfg(wz_link_owes)]
        fn fact_read_ahead(&self, _by: ReadBy<'_>) -> Option<bool> {
            Some(self.holds)
        }

        #[cfg(wz_link_owes)]
        fn fact_take_back(&self, _store: &dyn InputStore) -> bool {
            true
        }

        #[cfg(any(wz_link_owes, wz_waits_in_call))]
        fn fact_holds_input(&self) -> bool {
            self.holds
        }

        #[cfg(wz_link_owes)]
        fn fact_peer_counts(&self) -> Option<crate::session_drive::PeerCounts> {
            None
        }

        fn fact_close_turn(&self, _now_us: u64) -> CloseTurn {
            CloseTurn::Ended
        }

        fn fact_read_out_turn(&self, _now_us: u64) -> CloseTurn {
            CloseTurn::Ended
        }

        fn fact_asking_turn(&self, _asks: CloseAsks<'_>, _now_us: u64) -> CloseTurn {
            CloseTurn::Ended
        }

        #[cfg(wz_link_steps)]
        fn fact_step_due_ms(&self) -> Option<u64> {
            None
        }

        #[cfg(wz_link_steps)]
        fn fact_keeps_timer(&self) -> bool {
            false
        }
    }

    /// A link whose close's turns say that its session asked through it, where it did (`asked`), and
    /// that session: what turns the link was given, and how often the session was asked for what it
    /// asked or is answered by.
    struct AskedWire {
        asked: bool,
        turns: core::cell::RefCell<alloc::vec::Vec<&'static str>>,
        made: Cell<u32>,
    }

    impl AskedWire {
        fn turn(&self, name: &'static str) -> CloseTurn {
            self.turns.borrow_mut().push(name);
            if self.asked {
                CloseTurn::Asks
            } else {
                CloseTurn::Reads { due_us: 9 }
            }
        }

        fn answer(&self) -> Option<CloseAnswer> {
            self.made.set(self.made.get() + 1);
            CloseAnswer::of(&[0xa1; 16])
        }
    }

    impl FaceSession for AskedWire {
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

        fn end(&self) {}

        fn tell_end(&self) {}

        fn end_question(&self) -> Option<CloseQuestion> {
            self.answer().map(|answer| CloseQuestion::of(answer, 0))
        }

        fn answer_awaited(&self) -> Option<CloseAnswer> {
            self.answer()
        }

        fn close_reason(&self) -> Option<CloseReason> {
            None
        }

        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            BuildMessageReading::empty()
        }
    }

    impl LinkReadiness for AskedWire {
        #[cfg(wz_link_owes)]
        fn fact_owes_write_if_free(&self) -> Option<bool> {
            Some(false)
        }

        #[cfg(wz_link_owes)]
        fn fact_write_owed_now(&self) -> Result<(), LostCause> {
            Ok(())
        }

        #[cfg(wz_link_owes)]
        fn fact_read_ahead(&self, _by: ReadBy<'_>) -> Option<bool> {
            Some(false)
        }

        #[cfg(wz_link_owes)]
        fn fact_take_back(&self, _store: &dyn InputStore) -> bool {
            true
        }

        #[cfg(any(wz_link_owes, wz_waits_in_call))]
        fn fact_holds_input(&self) -> bool {
            false
        }

        #[cfg(wz_link_owes)]
        fn fact_peer_counts(&self) -> Option<crate::session_drive::PeerCounts> {
            None
        }

        fn fact_close_turn(&self, _now_us: u64) -> CloseTurn {
            self.turn("writes")
        }

        fn fact_read_out_turn(&self, _now_us: u64) -> CloseTurn {
            self.turn("reads")
        }

        fn fact_asking_turn(&self, asks: CloseAsks<'_>, _now_us: u64) -> CloseTurn {
            self.turns.borrow_mut().push(match asks {
                CloseAsks::Writes(_) => "writes what was asked",
                CloseAsks::Hears(_) => "hears the answer",
            });
            CloseTurn::Ended
        }

        #[cfg(wz_link_steps)]
        fn fact_step_due_ms(&self) -> Option<u64> {
            None
        }

        #[cfg(wz_link_steps)]
        fn fact_keeps_timer(&self) -> bool {
            false
        }
    }

    /// The turns of a close ask the session for nothing of a question where the link was asked none
    /// through: a close that only waits makes neither the question nor its answer. Where it was, each
    /// turn the link names it in is taken again with it. Turned red by a turn that asks the session
    /// before the link names one (`LentLink::close_turn`, `LentLink::read_out_turn`).
    #[test]
    fn a_close_asks_its_session_for_nothing_the_link_does_not_name() {
        // A build that asks nothing has no value of a question to say.
        let asks = CloseQuestion::MAY_ASK && CloseAnswer::of(&[0xa1; 16]).is_some();
        for asked in [false, true].into_iter().take(1 + usize::from(asks)) {
            let wire = AskedWire {
                asked,
                turns: core::cell::RefCell::default(),
                made: Cell::new(0),
            };
            let link = LentLink {
                session: &wire,
                facts: &wire,
            };
            let ends = [link.close_turn(5), link.read_out_turn(5)];
            let turns = wire.turns.borrow().clone();
            if asked {
                assert_eq!(ends, [CloseTurn::Ended; 2]);
                let each = [
                    "writes",
                    "writes what was asked",
                    "reads",
                    "hears the answer",
                ];
                assert_eq!(turns, each);
                assert_eq!(wire.made.get(), 2);
            } else {
                assert_eq!(ends, [CloseTurn::Reads { due_us: 9 }; 2]);
                assert_eq!(turns, ["writes", "reads"]);
                assert_eq!(wire.made.get(), 0, "asked for nothing");
            }
        }
    }

    struct ApartFace {
        id: FaceId,
        link: Link<ApartWire>,
        life: UnicastLink,
    }

    impl PeerParts for ApartFace {
        type Row = ();
        type Told = ();
        type Placed = ApartWire;
        type Made = core::convert::Infallible;
        type Dial = Dial<Answer>;
        type Replay = ();
        type Facts = ();
        type Ingress = ();
        type Lost = ();
        type Slot = ();
        type Words = ();
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = ();
        type Common = ();
        type Life = wz_session_core::link_life::FaceLife;
        type Up = wz_session_core::face_table::FaceUp;
    }

    impl PeerLink for ApartFace {
        type Pump = OwnedHeapLink;
        type MadeBy = OpenedLink<OwnedHeapLink>;

        fn hold_made(_: &mut PeerLocked<Self>, _: Self::MadeBy) {}
    }

    impl Seed for ApartFace {
        fn seed(self) -> Seeded<Self> {
            Seeded {
                id: self.id,
                link: self.link,
                life: self.life,
                lost: (),
            }
        }
    }

    /// A face whose link is held as a handle of the record's own kind, not as the link's parts,
    /// is read and ended through that handle alone. Turned red by a supervisor that reads a
    /// face's input or end off anything but the handle's `FaceWire`.
    #[test]
    fn a_face_whose_link_lies_apart_is_read_and_ended_through_its_handle() {
        let aborted = Rc::new(Cell::new(0));
        let apart = |holds, finished| ApartWire {
            holds,
            owes: false,
            finished,
            aborted: Rc::clone(&aborted),
            ended: alloc::sync::Arc::default(),
            told: Ended::default(),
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
        let read = faces.read_face(&(), 0, 0);
        assert!(read.input == LinkInput::Ended, "the handle's end read");
        assert_eq!(aborted.get(), 0, "CONTROL: nothing ended the link yet");
        faces.end_faces(&mut ());
        assert_eq!(aborted.get(), 1, "the handle ended the link");
    }

    /// An end of the faces ends every established link through its session, once, and then aborts
    /// it: whether that end writes a Close is the link's session's to say, as the session's
    /// dialect set it, so no link is aborted with what it holds unwritten because its peer is told
    /// nothing. The CONTROL is the link before the end, neither ended nor aborted. Turned red by
    /// an end of the faces that aborts a link it did not end first (`LinkSupervisor::end_faces`),
    /// which loses what a session that says nothing at its close still held.
    #[test]
    fn an_end_of_the_faces_ends_each_link_through_its_session_then_aborts_it() {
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
                told: Ended::default(),
            }),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, ApartFace> =
            Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
        assert_eq!(
            (aborted.get(), ended.load(Ordering::SeqCst)),
            (0, 0),
            "CONTROL: the link stands before the end"
        );
        faces.end_faces(&mut ());
        assert_eq!(ended.load(Ordering::SeqCst), 1, "the link was ended once");
        assert_eq!(aborted.get(), 1, "and aborted after");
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
        /// When, on the end's clock, the peer of a link that wrote all ends its stream: until
        /// then the link reads its peer.
        peer_ends_at_us: u64,
        room: Option<WaitOn>,
        /// Until when, on the end's clock, another thread holds the link's place.
        held_until_us: u64,
        /// The stack takes nothing at any turn, so the close's due does not move.
        takes_nothing: bool,
        seen: Rc<DrainSeen>,
    }

    impl DrainWire {
        /// A link whose stack takes its last byte at `done_at_us`, waited on for room by `room`.
        fn new(done_at_us: u64, room: Option<WaitOn>) -> Self {
            Self {
                done_at_us,
                peer_ends_at_us: 0,
                room,
                held_until_us: 0,
                takes_nothing: false,
                seen: Rc::default(),
            }
        }

        /// A link whose stack takes nothing, waited on for room by `room`.
        fn taking_nothing(room: Option<WaitOn>) -> Self {
            Self {
                takes_nothing: true,
                ..Self::new(DRAIN_WINDOW_US, room)
            }
        }

        /// The link, its peer ending its stream at `at_us` on the end's clock.
        fn peer_ends_at(self, at_us: u64) -> Self {
            Self {
                peer_ends_at_us: at_us,
                ..self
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

        #[cfg(wz_link_owes)]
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

        #[cfg(wz_link_owes)]
        fn write_owed_now(&self) -> Result<(), LostCause> {
            Ok(())
        }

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
                let due_us = self.done_at_us + DRAIN_WINDOW_US;
                // A link whose peer has not ended by its close's wait gives up on it then.
                if now_us < self.peer_ends_at_us && now_us < due_us {
                    return CloseTurn::Reads { due_us };
                }
                self.seen.ended_at_us.set(Some(now_us));
                return CloseTurn::Ended;
            }
            CloseTurn::Owes {
                due_us: if self.takes_nothing {
                    DRAIN_WINDOW_US
                } else {
                    now_us + DRAIN_WINDOW_US
                },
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
        link: Link<DrainWire>,
        life: UnicastLink,
    }

    impl PeerParts for DrainFace {
        type Row = ();
        type Told = ();
        type Placed = DrainWire;
        type Made = core::convert::Infallible;
        type Dial = Dial<Answer>;
        type Replay = ();
        type Facts = ();
        type Ingress = ();
        type Lost = ();
        type Slot = ();
        type Words = ();
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = ();
        type Common = ();
        type Life = wz_session_core::link_life::FaceLife;
        type Up = wz_session_core::face_table::FaceUp;
    }

    impl PeerLink for DrainFace {
        type Pump = OwnedHeapLink;
        type MadeBy = OpenedLink<OwnedHeapLink>;

        fn hold_made(_: &mut PeerLocked<Self>, _: Self::MadeBy) {}
    }

    impl Seed for DrainFace {
        fn seed(self) -> Seeded<Self> {
            Seeded {
                id: self.id,
                link: self.link,
                life: self.life,
                lost: (),
            }
        }
    }

    /// The waits of a stack whose sockets take bytes again each at a time of its own clock, which its
    /// waits move: to the first of those of what one names, or by its whole bound. How many it was asked,
    /// and whether each was for room alone. Its sleeps for room last until it comes unless `looks`.
    #[derive(Default)]
    struct RoomAt {
        now_us: core::sync::atomic::AtomicU64,
        /// The sockets, each with when it has room.
        sockets: &'static [(usize, u64)],
        looks: bool,
        waits: AtomicU32,
        input_asked: core::sync::atomic::AtomicBool,
    }

    impl RoomAt {
        fn times(sockets: &'static [(usize, u64)]) -> Self {
            Self {
                sockets,
                ..Self::default()
            }
        }

        fn now_us(&self) -> u64 {
            self.now_us.load(Ordering::SeqCst)
        }
    }

    impl LinkWaits for RoomAt {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, on: &[LinkWait], timeout_us: u64) {
            let _ = self.wait_ready(&mut on.to_vec(), timeout_us);
        }

        fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
            self.waits.fetch_add(1, Ordering::SeqCst);
            if on.iter().any(|wait| wait.input || !wait.room) {
                self.input_asked.store(true, Ordering::SeqCst);
            }
            let named = |at: usize| on.iter().any(|wait| wait.on == WaitOn::Socket(at));
            let rooms = self.sockets.iter().filter(|(at, _)| named(*at));
            let now_us = self.now_us();
            let over_us = now_us + timeout_us;
            let room_us = rooms.map(|(_, us)| *us).min().unwrap_or(u64::MAX);
            let ends_us = room_us.max(now_us).min(over_us);
            self.now_us.store(ends_us, Ordering::SeqCst);
            usize::from(room_us <= ends_us)
        }

        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }

        fn parks_for_room(&self, _on: WaitOn, _apart: bool) -> bool {
            !self.looks
        }
    }

    /// The longest a drain of these links sleeps without hearing of their peers.
    const HEARS_US: u64 = crate::session_drive::hears_within_us(DRAIN_WINDOW_US);

    /// A link that wrote all and has its peer to read to the peer's end is waited on for its room
    /// until then and for nothing after: its reader reads the peer out, in what is left of the time
    /// the drain answers. Turned red by a drain that waits for the peer's end or for the link's
    /// input, or one that answers no link left.
    #[test]
    fn an_end_leaves_a_link_that_wrote_all_to_its_reader() {
        let wire = DrainWire::new(10_000, Some(WaitOn::Socket(3))).peer_ends_at(25_000);
        let seen = wire.seen();
        let dial = DrainFace {
            id: 100,
            link: Link::Placed(wire),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, DrainFace> =
            Supervised::new(Net, dial, 2, 2).expect("the heap holds two waits");
        let stack = RoomAt::times(&[(3, 10_000)]);
        let read_by = faces.end(
            CloseDrain {
                waits: &stack,
                sleep_us: SleepUs::new(&mut |_| panic!("the link names its waits")),
                clock: RestClock::begun_at(0, || None),
            },
            || stack.now_us(),
        );
        assert_eq!(read_by, DRAIN_WINDOW_US, "the time its reader has");
        assert_eq!(
            seen.ended_at_us.get(),
            None,
            "its peer's end is left to its reader"
        );
        assert_eq!(
            stack.waits.load(Ordering::SeqCst),
            1,
            "one wait, until its stack took all"
        );
        assert!(
            !stack.input_asked.load(Ordering::SeqCst),
            "waited on for its room alone"
        );
        assert_eq!(seen.told.get(), 1, "told once");
        assert_eq!(seen.ended.get(), 1, "ended once");
        assert_eq!(seen.aborted.get(), 1, "let go of once");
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
        let stack = RoomAt::times(&[(3, 50_000), (4, 30_000)]);
        faces.end(
            CloseDrain {
                waits: &stack,
                sleep_us: SleepUs::new(&mut |_| panic!("every link names its room")),
                clock: RestClock::begun_at(0, || None),
            },
            || stack.now_us(),
        );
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
            stack.now_us(),
            50_000,
            "the end took the slower link's time, not the sum"
        );
        let waits = u64::from(stack.waits.load(Ordering::SeqCst));
        assert!(
            waits <= 50_000 / HEARS_US + 2,
            "{waits} waits: each ends at the room of one or to hear of their peers"
        );
        assert!(
            !stack.input_asked.load(Ordering::SeqCst),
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
    /// no tick of the close's clock), or one that sleeps past the look.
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
        let stack = RoomAt::default();
        let slept = Rc::new(core::cell::RefCell::new(Vec::new()));
        faces.end_faces_draining(CloseDrain {
            waits: &stack,
            sleep_us: SleepUs::new(&mut |us| slept.borrow_mut().push(us)),
            clock: RestClock::begun_at(0, || None),
        });
        assert_eq!(seen.ended_at_us.get(), Some(3_000));
        assert_eq!(seen.ended.get(), 1);
        assert_eq!(
            *slept.borrow(),
            [1_000, 1_000, 1_000],
            "a look of a millisecond each"
        );
        assert_eq!(
            stack.waits.load(Ordering::SeqCst),
            0,
            "no wait on the stack"
        );
    }

    /// A drain over a stack whose waits end before a link's room does looks at the link each millisecond,
    /// as nothing else tells it. Turned red by a drain that asks its stack nothing
    /// (`LinkWaits::parks_for_room`).
    #[test]
    fn a_drain_over_waits_that_room_does_not_end_looks_each_millisecond() {
        let link = DrainWire::new(5_000, Some(WaitOn::Socket(3)));
        let dial = DrainFace {
            id: 100,
            link: Link::Placed(link),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, DrainFace> =
            Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
        let stack = RoomAt {
            looks: true,
            ..RoomAt::default()
        };
        let mut sleeps = |_| panic!("the link names its room");
        let drain = CloseDrain {
            waits: &stack,
            sleep_us: SleepUs::new(&mut sleeps),
            clock: RestClock::begun_at(0, || None),
        };
        faces.end(drain, || stack.now_us());
        assert_eq!(stack.waits.load(Ordering::SeqCst), 5);
    }

    /// A stack each of whose waits ends after `each_us` of its time as something came, whatever it names.
    struct EndedEach(u64);

    /// The time of the host [`EndedEach`] waits on, in microseconds: of the one test that waits on it.
    static HOST_US: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

    impl LinkWaits for EndedEach {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {
            HOST_US.fetch_add(self.0, Ordering::SeqCst);
        }

        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
    }

    /// Over a session's clock that stands still, as a program's does that waits in its close, a drain
    /// goes by what its waits took: one each of whose waits is ended early, by a peer that speaks without
    /// pause or one that takes a little now and then, ends its link neither before the peer took all nor
    /// long after. Turned red by a drain that counts such a wait as a look, whatever it took
    /// (`RestClock::rested`): of waits of a tenth of a look it gives up on a living peer in a tenth of its
    /// time, and of long ones it stands for many times as long.
    #[test]
    fn a_drain_over_a_clock_that_stands_goes_by_what_its_waits_took() {
        const DONE_US: u64 = 600_000;
        for each_us in [100, 20_000] {
            let dial = DrainFace {
                id: 100,
                link: Link::Placed(DrainWire::new(DONE_US, Some(WaitOn::Socket(3)))),
                life: idle_life(),
            };
            let mut faces: Supervised<Net, DrainFace> =
                Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
            HOST_US.store(0, Ordering::SeqCst);
            let mut sleeps = |_| panic!("the link names its room");
            let drain = CloseDrain {
                waits: &EndedEach(each_us),
                sleep_us: SleepUs::new(&mut sleeps),
                clock: RestClock::begun_at(0, || Some(HOST_US.load(Ordering::SeqCst))),
            };
            faces.end(drain, || 0);
            assert_eq!(
                HOST_US.load(Ordering::SeqCst),
                DONE_US,
                "waits of {each_us} us"
            );
        }
    }

    /// A drain whose own thread reads the peers waits for what one sends with its link's room, and for
    /// what the peer of a link that wrote all sends; one whose thread does not waits for room alone. A
    /// link that names nothing to wait for makes the wait a look. Turned red by a drain that leaves a
    /// peer's input out, which a peer that sends before it reads on is waiting for, or that names it
    /// unread.
    #[test]
    fn a_drain_waits_for_what_the_peers_it_reads_send() {
        let on = WaitOn::Socket(3);
        let wire = DrainWire::new(1, Some(on));
        type Names = fn(&mut DrainRest, &mut OwingWaits, &DrainWire);
        let named = |hears: bool, named: Names, wire: &DrainWire| {
            let mut on = OwingWaits::new_static();
            let mut rest = DrainRest::of(hears, true);
            named(&mut rest, &mut on, wire);
            (on.to_vec(), rest.looks)
        };
        let room: Names = |rest, on, wire| rest.for_room(on, &wire, true);
        let unheard: Names = |rest, on, wire| rest.for_room(on, &wire, false);
        let input: Names = |rest, on, wire| rest.for_input(on, &wire);
        assert_eq!(
            named(true, room, &wire),
            (vec![LinkWait::input_or_room(on)], false)
        );
        assert_eq!(named(false, room, &wire), (vec![LinkWait::room(on)], false));
        assert_eq!(
            named(true, input, &wire),
            (vec![LinkWait::input(on)], false)
        );
        assert_eq!(named(false, input, &wire), (vec![], false));
        // A link whose peer no turn reads, a datagram socket's: its input would end each wait at once.
        assert_eq!(
            named(true, unheard, &wire),
            (vec![LinkWait::room(on)], false)
        );
        let mute = DrainWire::new(1, None);
        assert_eq!(named(false, room, &mute), (vec![], true));
    }

    /// The close of a session's one face is drained by turns in a build whose session is closed beside
    /// other threads: its link writes on between two waits the caller makes, and is ended once it owes
    /// nothing. Turned red by a table of one face whose link drains its close whole in one call
    /// (`FacePlaces::closes_side_by_side`): no turn is made and no wait either.
    #[cfg(feature = "closes-by-turns")]
    #[test]
    fn the_close_of_a_sessions_one_face_is_drained_by_turns() {
        const { assert!(!<TestTable<DrainFace, 1> as FacePlaces<DrainFace>>::TAKES) };
        let link = DrainWire::new(30_000, Some(WaitOn::Socket(3)));
        let seen = link.seen();
        let dial = DrainFace {
            id: 100,
            link: Link::Placed(link),
            life: idle_life(),
        };
        let mut faces: Supervised<Net, DrainFace, 1> =
            Supervised::new(Net, dial, 1, 1).expect("the heap holds a wait");
        let stack = RoomAt::times(&[(3, 30_000)]);
        faces.end(
            CloseDrain {
                waits: &stack,
                sleep_us: SleepUs::new(&mut |_| panic!("the link names its room")),
                clock: RestClock::begun_at(0, || None),
            },
            || stack.now_us(),
        );
        assert_eq!(seen.told.get(), 1, "told ahead of its turns");
        assert_eq!(seen.ended_at_us.get(), Some(30_000));
        assert!(stack.waits.load(Ordering::SeqCst) > 0);
    }

    /// A link whose place another thread holds as the drain begins is looked at again while
    /// another link still owes, and drained beside it once the place comes free: the link held
    /// until 20 ms and done at 30 ms ends at 30 ms, inside the 50 ms the slower link takes. Turned
    /// red by a drain that passes a held link over for good (it would end only at its holder's
    /// close) or waits for it in turn (`drain_closes`).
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
        let stack = RoomAt::times(&[(3, 50_000), (4, 30_000)]);
        faces.end(
            CloseDrain {
                waits: &stack,
                sleep_us: SleepUs::new(&mut |_| panic!("the slower link names its room")),
                clock: RestClock::begun_at(0, || None),
            },
            || stack.now_us(),
        );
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
        assert_eq!(stack.now_us(), 50_000, "the slower link's time");
        let waits = u64::from(stack.waits.load(Ordering::SeqCst));
        assert!(
            waits <= 20 + 30_000 / HEARS_US + 2,
            "{waits} waits: a look while the place was held, and none after"
        );
    }

    /// A drain left with links whose places other threads hold, and none it reaches that owes,
    /// ends at once: a holder may wait for the session the end holds, and closes its link whole as
    /// it lets go. Turned red by a drain that waits on a held place (the place is held for good,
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
        let stack = RoomAt::times(&[]);
        faces.end(
            CloseDrain {
                waits: &stack,
                sleep_us: SleepUs::new(&mut |_| panic!("nothing reached owes")),
                clock: RestClock::begun_at(0, || None),
            },
            || stack.now_us(),
        );
        assert_eq!(
            seen.held_turns.get(),
            1,
            "one turn, which found the place held"
        );
        assert_eq!(stack.waits.load(Ordering::SeqCst), 0, "no wait");
        assert_eq!(seen.ended_at_us.get(), None, "not drained here");
        assert_eq!(
            seen.ended.get(),
            1,
            "its close left to the end that follows"
        );
    }

    /// The waits of a stack that move no clock, each of whose waits ends at once: how many were
    /// made and the longest bound one was asked. Past `MOST` waits the drain is taken to run for
    /// good, and fails.
    #[derive(Default)]
    struct StillWaits {
        waits: AtomicU32,
        longest_us: core::sync::atomic::AtomicU64,
    }

    impl StillWaits {
        const MOST: u32 = 2_000;
    }

    impl LinkWaits for StillWaits {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, on: &[LinkWait], timeout_us: u64) {
            let _ = self.wait_ready(&mut on.to_vec(), timeout_us);
        }

        fn wait_ready(&self, _on: &mut [LinkWait], timeout_us: u64) -> usize {
            let made = self.waits.fetch_add(1, Ordering::SeqCst);
            assert!(
                made < Self::MOST,
                "the drain still waits after {} waits that move no clock",
                Self::MOST
            );
            self.longest_us.fetch_max(timeout_us, Ordering::SeqCst);
            0
        }

        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
    }

    /// A link whose stack takes nothing more, drained on waits that move no
    /// clock (as a program's time base stands still while the program waits in its close), is given
    /// up on at its close's wait counted on the waits the drain took, each of them as long as the drain
    /// may go without hearing of the link's peer. Turned red by a drain whose dues are read off a clock
    /// its waits do not move (it waits for good, and the stack's `MOST` fails it), by one that sleeps to
    /// the close's due, past a byte the peer took that nothing tells of, or by one that looks between.
    #[test]
    fn a_drain_gives_up_on_a_full_stack_at_its_close_wait_counted_on_its_waits() {
        let link = DrainWire::taking_nothing(Some(WaitOn::Socket(3)));
        let seen = link.seen();
        let mut faces: Supervised<Net, DrainFace> = Supervised::new(
            Net,
            DrainFace {
                id: 100,
                link: Link::Placed(link),
                life: idle_life(),
            },
            1,
            2,
        )
        .expect("the heap holds two waits");
        let still = StillWaits::default();
        faces.end_faces_draining(CloseDrain {
            waits: &still,
            sleep_us: SleepUs::new(&mut |_| panic!("the link names its room")),
            clock: RestClock::begun_at(0, || None),
        });
        assert_eq!(
            seen.ended_at_us.get(),
            Some(DRAIN_WINDOW_US),
            "given up on at its close's wait"
        );
        assert_eq!(
            u64::from(still.waits.load(Ordering::SeqCst)),
            DRAIN_WINDOW_US / HEARS_US,
            "a wait for each time the peer is heard of"
        );
        assert_eq!(
            still.longest_us.load(Ordering::SeqCst),
            HEARS_US,
            "no wait past a word of the peer's"
        );
        assert_eq!(seen.told.get(), 1, "told once");
        assert_eq!(seen.ended.get(), 1, "ended once");
        assert_eq!(seen.aborted.get(), 1, "let go of once");
    }

    /// The waits of a stack each of which room ends 100 us after it began, on a clock of steps of
    /// `step_us`.
    struct EarlyRoom {
        gone_us: core::sync::atomic::AtomicU64,
        step_us: u64,
    }

    impl EarlyRoom {
        const ROOM_AFTER_US: u64 = 100;

        fn now_us(&self) -> u64 {
            self.gone_us.load(Ordering::SeqCst) / self.step_us * self.step_us
        }
    }

    impl LinkWaits for EarlyRoom {
        type Wake = crate::session_drive::StackWake;

        fn wait(&self, _on: &[LinkWait], _timeout_us: u64) {
            self.gone_us
                .fetch_add(Self::ROOM_AFTER_US, Ordering::SeqCst);
        }

        fn wait_room(&self, _on: WaitOn, _timeout_us: u64) -> bool {
            true
        }
    }

    /// A link whose stack answers room after a tenth of each wait and takes nothing is given up on
    /// at its close's wait by the session's clock, and by one of steps of 10 ms within the waits of
    /// one step of it. Turned red by a drain that counts a wait that room ended as the whole wait,
    /// which gives up ten times too early.
    #[test]
    fn a_drain_whose_waits_room_ends_early_goes_by_the_sessions_clock() {
        for (step_us, early_us) in [(1, 0), (10_000, 100_000)] {
            let link = DrainWire::taking_nothing(Some(WaitOn::Socket(3)));
            let seen = link.seen();
            let dial = DrainFace {
                id: 100,
                link: Link::Placed(link),
                life: idle_life(),
            };
            let mut faces: Supervised<Net, DrainFace> =
                Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
            let waits = EarlyRoom {
                gone_us: Default::default(),
                step_us,
            };
            let mut sleeps = |_| panic!("the link names its room");
            let drain = CloseDrain {
                waits: &waits,
                sleep_us: SleepUs::new(&mut sleeps),
                clock: RestClock::begun_at(waits.now_us(), || None),
            };
            faces.end(drain, || waits.now_us());
            assert_eq!(seen.ended_at_us.get(), Some(DRAIN_WINDOW_US), "{step_us}");
            let gone_us = waits.gone_us.load(Ordering::SeqCst);
            assert!(
                (DRAIN_WINDOW_US - early_us..=DRAIN_WINDOW_US).contains(&gone_us),
                "a clock of steps of {step_us} us: given up on after {gone_us} us"
            );
        }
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
        let stack = RoomAt::times(&[(3, 3_000)]);
        faces.end(
            CloseDrain {
                waits: &stack,
                sleep_us: SleepUs::new(&mut |_| panic!("the link names its room")),
                clock: RestClock::begun_at(0, || None),
            },
            || stack.now_us(),
        );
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
        let stack = RoomAt::times(&[(3, 3_000)]);
        faces.end(
            CloseDrain {
                waits: &stack,
                sleep_us: SleepUs::new(&mut |_| panic!("no drain sleeps")),
                clock: RestClock::begun_at(0, || None),
            },
            || stack.now_us(),
        );
        assert_eq!(
            seen.told.get(),
            0,
            "told nothing apart: its own end tells it"
        );
        assert_eq!(seen.ended_at_us.get(), None, "no turn of a drain beside it");
        assert_eq!(stack.waits.load(Ordering::SeqCst), 0, "no wait of a drain");
        assert_eq!(seen.ended.get(), 1, "ended once, by its own end");
        assert_eq!(seen.aborted.get(), 1, "let go of once");
    }

    /// The faces owe a write while a face's link owes its stack the rest of a frame, and not once
    /// the link there owes nothing. The CONTROL is the dial role's link before, which owes nothing.
    /// Turned red by a write owed read off anything but the faces' links.
    #[cfg(wz_link_owes)]
    #[test]
    fn the_faces_owe_a_write_while_a_faces_link_owes_one() {
        let aborted = Rc::new(Cell::new(0));
        let apart = |owes| ApartWire {
            holds: false,
            owes,
            finished: false,
            aborted: Rc::clone(&aborted),
            ended: alloc::sync::Arc::default(),
            told: Ended::default(),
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
        faces.end_faces(&mut ());
    }

    /// The owner of what a confined face's place holds in the tests below: one test's thread.
    struct TestOwner;

    // SAFETY: every value of a `Confined<TestOwner>` kind is made and reached by the one thread
    // of the test that made it.
    unsafe impl crate::sync::ConfinedOwner for TestOwner {
        type PlaceLock = wz_host_sync::Flag;
        type Holders = crate::sync::HeldByOneTask;
    }

    /// The owner of what a place no change of which is asked inside a hold holds in the tests
    /// below: one test's thread.
    struct UnnestedOwner;

    // SAFETY: as `TestOwner`'s.
    unsafe impl crate::sync::ConfinedOwner for UnnestedOwner {
        type PlaceLock = crate::sync::UnnestedFlag;
        type Holders = crate::sync::HeldByOneTask;
    }

    /// A place no change of which is asked inside a hold keeps no note for one: a close and a let
    /// go are made as they are asked, and a send held before them writes while one after the let go
    /// finds no parts to write on. Turned red by a change left for a holder that never looks
    /// (`UnnestedFlag`'s leave answering a held place), or by a place that keeps a note for one.
    #[test]
    fn a_place_no_change_of_which_is_asked_inside_a_hold_makes_each_at_once() {
        let (aborted, ended, sent) = (Rc::new(Cell::new(0)), Ended::default(), Ended::default());
        let site = FaceSite::<crate::sync::Confined<UnnestedOwner>, ApartParts>::empty();
        // Read when the test is built: the lock's keeping is a constant of its type.
        const _: () = assert!(
            !<crate::sync::UnnestedFlag as wz_host_sync::NotedRawMutex>::KEEPS,
            "no note kept"
        );
        assert!(site.hold(sent_parts(&aborted, &ended, &sent)).is_none());
        {
            let mut send = site.hold_send().expect("a free place is held");
            send.tx()
                .expect("the held parts' send part")
                .fetch_add(10, Ordering::SeqCst);
            assert_eq!(site.try_lend(|_| ()), Lend::Held, "held by the send");
        }
        site.close_or_next();
        assert_eq!(ended.load(Ordering::SeqCst), 1, "the close told at once");
        assert!(holds_parts(&site), "CONTROL: a close lets no parts go");
        site.empty_or_next();
        assert!(
            site.hold_send().is_none(),
            "no send reaches the parts let go of"
        );
        assert_eq!(
            sent.load(Ordering::SeqCst),
            10,
            "and nothing more is written"
        );
        assert!(site.hold(sent_parts(&aborted, &ended, &sent)).is_none());
        assert!(
            holds_parts(&site),
            "the next link's parts are not let go of"
        );
        assert_eq!(ended.load(Ordering::SeqCst), 1, "nor closed");
    }

    /// A debug build fails a change asked inside a hold of a place that keeps none, which would
    /// otherwise be lost. Turned red by a change dropped there in silence (`FaceSite::leave`).
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "a change of a place that keeps none is asked inside a hold of it")]
    fn a_change_asked_inside_a_hold_of_a_place_that_keeps_none_fails() {
        let site = FaceSite::<crate::sync::Confined<UnnestedOwner>, ApartParts>::empty();
        let parts = held_parts(&Rc::new(Cell::new(0)), &Ended::default());
        assert!(site.hold(parts).is_none());
        let _ = site.lend(|_| site.empty_or_next());
    }

    /// The parts of a face's link in a face's place: its wire, while it holds one, and the count a
    /// test's send adds to.
    struct ApartParts(Option<ApartWire>, Ended);

    // SAFETY: the parts' `Rc` is reached by the thread of the test that made them alone; another
    // thread of a test reaches the parts only to tell their wire an end or to send, which it counts
    // in an atomic. Nothing of them is bound to a thread.
    unsafe impl FaceParts for ApartParts {}

    impl WireParts for ApartParts {
        type Session = ApartWire;

        #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
        type Count = Ended;

        fn link(&self) -> Option<LentLink<'_, ApartWire>> {
            self.0.as_ref().map(|wire| LentLink {
                session: wire,
                facts: wire,
            })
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
                #[cfg(feature = "link-loss-detail")]
                framed_data_this_life: counted,
            }
        }

        #[cfg(feature = "link-loss-count")]
        fn count_lost(&self) {
            self.fetch_add(1, Ordering::SeqCst);
        }

        #[cfg(feature = "link-loss-count")]
        fn take_never_left(&self) -> wz_session_core::link::NeverLeft {
            wz_session_core::link::NeverLeft::default()
        }

        #[cfg(wz_link_stats)]
        fn stats(&self) -> wz_session_core::stats::TransportStatsReport {
            counted_totals(u64::from(self.load(Ordering::SeqCst))).stats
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
            #[cfg(feature = "link-loss-detail")]
            framed_data_this_life: frames,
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
        /// The place of the face the row's link joined, that of one it joins once its join is
        /// next read, and how often its close was left.
        face: Cell<Option<&'s FaceSite<K, ApartParts>>>,
        joins: Cell<Option<&'s FaceSite<K, ApartParts>>>,
        left: Cell<u32>,
    }

    impl<'s, K: LockKind> OnSite<'s, K> {
        /// The row of `site`, its link ended by `end`.
        fn new(site: &'s FaceSite<K, ApartParts>, end: Rc<HeldEnd>) -> Self {
            Self {
                site,
                end,
                reads: Cell::new(0),
                face: Cell::new(None),
                joins: Cell::new(None),
                left: Cell::new(0),
            }
        }

        /// The row, its link joined to the face whose place is `face`.
        fn joined_to(self, face: &'s FaceSite<K, ApartParts>) -> Self {
            self.face.set(Some(face));
            self
        }

        /// The row, its link joined to the face whose place is `face` after the next reading of
        /// its join.
        fn joining(self, face: &'s FaceSite<K, ApartParts>) -> Self {
            self.joins.set(Some(face));
            self
        }
    }

    impl<K: LockKind> SiteRow for OnSite<'_, K> {
        type Kind = K;
        type Parts = ApartParts;
        type End = Rc<HeldEnd>;
        const JOINS: bool = true;

        fn site(&self) -> &FaceSite<K, ApartParts> {
            self.reads.set(self.reads.get() + 1);
            self.site
        }

        fn end(&self) -> Rc<HeldEnd> {
            self.reads.set(self.reads.get() + 1);
            Rc::clone(&self.end)
        }

        fn face_site(&self) -> Option<&FaceSite<K, ApartParts>> {
            let read = self.face.get();
            if let Some(face) = self.joins.take() {
                self.face.set(Some(face));
            }
            read
        }

        fn leave_close(&self) {
            self.left.set(self.left.get() + 1);
        }
    }

    /// Parts holding an established wire that holds input, its aborts counted in `aborted` and
    /// its ends in `ended`.
    fn held_parts(aborted: &Rc<Cell<u32>>, ended: &Ended) -> ApartParts {
        sent_parts(aborted, ended, &Ended::default())
    }

    /// [`held_parts`] whose send part is `sent`, the count a test's send adds to.
    fn sent_parts(aborted: &Rc<Cell<u32>>, ended: &Ended, sent: &Ended) -> ApartParts {
        ApartParts(
            Some(ApartWire {
                holds: true,
                owes: false,
                finished: false,
                aborted: Rc::clone(aborted),
                ended: alloc::sync::Arc::clone(ended),
                told: Ended::default(),
            }),
            alloc::sync::Arc::clone(sent),
        )
    }

    /// Whether the place holds parts, read by a lend of it.
    fn holds_parts<K: LockKind>(site: &FaceSite<K, ApartParts>) -> bool {
        site.lend(|_| ()).is_some()
    }

    /// A close and a let go of the parts are made at once to a free place; left while the place is
    /// held, the calling thread's own lend included, they are made once as it lets go, the close
    /// told through the wire before the parts go, however often each was left; and a change left
    /// to an empty place is not the next link's. Turned red by a change made twice or not at all
    /// (`FaceSite::carry_out`, `FaceSite::leave`), one made while the place is held, or one kept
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
            (ended.load(Ordering::SeqCst), held.0.is_some())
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

    /// A link that joined another row's face is written with that face's place held as well as its
    /// own: while another holder has the face's place, its close is told nothing and is left to the
    /// look that loses it, a turn of its close finds it held, and no send reaches its session; and
    /// the holder, which reaches the face's own link alone, makes none of it as it lets go. The
    /// CONTROL is a row that joined none, which the held place keeps from nothing. Turned red by a
    /// view that tries the row's place alone (`after_face`), which would write beside the face's
    /// send.
    #[test]
    fn a_joined_link_is_written_under_the_place_of_its_face() {
        let aborted = Rc::new(Cell::new(0));
        let (ended, faces) = (Ended::default(), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let face = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        assert!(face.hold(held_parts(&aborted, &faces)).is_none());
        let told = |ended: &Ended| ended.load(Ordering::SeqCst);
        let own = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&own, None, None) };
        assert!(face.lend(|_| placed.wire().close()).is_some());
        assert_eq!(told(&ended), 1, "CONTROL: a link of no face but its own");

        let row = OnSite::new(&site, Rc::new(HeldEnd::default())).joined_to(&face);
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&row, None, None) };
        let at = placed.wire();
        at.close();
        assert_eq!(
            (told(&ended), row.left.get()),
            (2, 0),
            "closed at once with the face's place free"
        );
        let inside = face.lend(|_| {
            at.close();
            FaceSession::end(&at);
            let turn = at.close_turn(0);
            let sent = at.try_session(|_| ());
            (told(&ended), turn, matches!(sent, Lend::Held))
        });
        assert_eq!(inside, Some((2, CloseTurn::Held, true)));
        assert_eq!(
            (told(&ended), told(&faces), row.left.get()),
            (2, 0, 2),
            "each close was left to the look, and the holder told neither link"
        );
    }

    /// A link that joins a face after a writer read that it joined none, and before the writer held
    /// the row's place, is held under both places all the same: a hold to write takes the face's
    /// place too, or finds it held, and a close found so is left to the look. The CONTROL is a row
    /// that joins none, held by its own place alone. Turned red by a hold that does not read the
    /// join again under the row's place (`JoinRead::stands`).
    #[test]
    fn a_link_that_joins_as_its_place_is_taken_is_held_with_its_faces() {
        let aborted = Rc::new(Cell::new(0));
        let (ended, faces) = (Ended::default(), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let face = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        assert!(face.hold(held_parts(&aborted, &faces)).is_none());
        let row = || OnSite::new(&site, Rc::new(HeldEnd::default()));
        for waits in [false, true] {
            let own = row();
            let Lend::Lent(held) = hold_written(&own, waits) else {
                panic!("CONTROL: a free place is held");
            };
            assert!(face.try_hold_for_placing().is_some(), "CONTROL");
            assert!(held.alone().is_some(), "CONTROL: held by its own place");

            let own = row().joining(&face);
            let Lend::Lent(held) = hold_written(&own, waits) else {
                panic!("both places are free");
            };
            assert!(face.try_hold_for_placing().is_none(), "the face's is held");
            assert!(site.try_hold_for_placing().is_none(), "and the row's");
            assert!(held.alone().is_none(), "and neither is kept alone");
            assert!(face.try_hold_for_placing().is_some(), "both let go of");
            assert!(site.try_hold_for_placing().is_some());
        }
        let own = row().joining(&face);
        let mut runs = 0;
        for waits in [false, true] {
            let lent = lend_written(&own, waits, |_| {
                runs += 1;
                face.try_hold_for_placing().is_none()
            });
            assert!(
                matches!(lent, Lend::Lent(true)),
                "a lend runs under the face's place too"
            );
        }
        assert_eq!(runs, 2, "each ran once");
        for held in [&face, &site] {
            let lent = held.lend(|_| lend_written(&own, false, |_| runs += 1));
            assert!(
                matches!(lent, Some(Lend::Held)),
                "a place held is waited for by no lend that tries"
            );
        }
        assert_eq!(runs, 2, "and nothing runs on it");
        let (tried, closing) = (row().joining(&face), row().joining(&face));
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&closing, None, None) };
        let inside = face.lend(|_| {
            let held = matches!(hold_written(&tried, false), Lend::Held);
            placed.wire().close();
            (held, ended.load(Ordering::SeqCst), closing.left.get())
        });
        assert_eq!(
            inside,
            Some((true, 0, 1)),
            "the face's place found held, and the close left to the look"
        );
        assert_eq!(ended.load(Ordering::SeqCst), 0, "told by no holder");
    }

    /// A change left while the place is held is kept in its lock's word and made by the holder as
    /// it lets go, in the release that finds it, and none is left after; a free place keeps none,
    /// its change made at once by the leaver. So for a kind no other thread reaches and for a kind
    /// of a lock of the value's own. CONTROL: a hold with nothing left to it makes nothing. Turned
    /// red by a let go that frees the place past a change left to it (`FaceSite::let_go` not
    /// handed it by `PlaceHold::let_go_noted`), a leave that keeps a change on a free place
    /// (`FaceSite::leave`), or a change made twice.
    #[test]
    fn a_change_left_inside_a_hold_is_made_as_it_lets_go_for_either_kind() {
        a_change_left_inside_a_hold_is_made_as_it_lets_go::<crate::sync::Confined<TestOwner>>();
        #[cfg(any(unix, windows))]
        a_change_left_inside_a_hold_is_made_as_it_lets_go::<crate::sync::Shared>();
    }

    /// [`a_change_left_inside_a_hold_is_made_as_it_lets_go_for_either_kind`] on a site of kind `K`.
    fn a_change_left_inside_a_hold_is_made_as_it_lets_go<K: LockKind>() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<K, ApartParts>::empty();
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        assert_eq!(site.lend(|_| ()), Some(()), "CONTROL: the lend ran");
        assert_eq!(ended.load(Ordering::SeqCst), 0, "CONTROL: and made nothing");
        let inside = site.lend(|_| {
            site.close_or_next();
            site.empty_or_next();
            (ended.load(Ordering::SeqCst), site.holds_next())
        });
        assert_eq!(
            inside,
            Some((0, true)),
            "both left to the holder, kept in the place's word"
        );
        assert_eq!(ended.load(Ordering::SeqCst), 1, "the close told once");
        assert!(!holds_parts(&site), "the parts let go of");
        assert!(!site.holds_next(), "and nothing left after");
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        site.close_or_next();
        assert_eq!(
            ended.load(Ordering::SeqCst),
            2,
            "a close left to a free place made at once"
        );
        assert!(!site.holds_next(), "and kept by nobody");
    }

    /// A link's peer is told the link ends, and the link is left open to be read: at once where the
    /// place is free, and by its holder as it lets go where it is held, no close told with it. A
    /// joined link whose face's place is held has its close left whole to the look that loses it,
    /// as no holder of that place reaches it. Turned red by a tell that is dropped where the place
    /// is held (`SiteWire::tell_end` trying the place alone), or one its holder makes a close
    /// (`close_held`).
    #[cfg(feature = "listen")]
    #[test]
    fn a_link_is_told_it_ends_by_its_places_holder_and_not_closed() {
        type Site = FaceSite<crate::sync::Confined<TestOwner>, ApartParts>;
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let (site, face) = (Site::empty(), Site::empty());
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        assert!(face.hold(held_parts(&aborted, &Ended::default())).is_none());
        let counts = |parts: &ApartParts| {
            let told = parts
                .0
                .as_ref()
                .map(|wire| wire.told.load(Ordering::SeqCst));
            (told, ended.load(Ordering::SeqCst))
        };
        let own = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&own, None, None) };
        placed.wire().tell_end();
        assert_eq!(site.lend(|parts| counts(parts)), Some((Some(1), 0)));
        let inside = site.lend(|parts| {
            placed.wire().tell_end();
            (counts(parts), site.holds_next())
        });
        assert_eq!(inside, Some(((Some(1), 0), true)), "left to the holder");
        assert_eq!(site.lend(|parts| counts(parts)), Some((Some(2), 0)));
        assert!(!site.holds_next(), "and made once");

        let row = OnSite::new(&site, Rc::new(HeldEnd::default())).joined_to(&face);
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&row, None, None) };
        assert!(face.lend(|_| placed.wire().tell_end()).is_some());
        assert_eq!(row.left.get(), 1, "left to the look");
        assert_eq!(site.lend(|parts| counts(parts)), Some((Some(2), 0)));
    }

    /// What a link its program steps was asked to write, in order.
    #[cfg(all(feature = "listen", feature = "app-link"))]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Wrote {
        Left,
        End,
        Close,
    }

    /// The session's half of an established link its program steps, asked by another thread than the
    /// step's while `elsewhere`.
    #[cfg(all(feature = "listen", feature = "app-link"))]
    #[derive(Clone, Default)]
    struct SteppedSession {
        elsewhere: Rc<Cell<bool>>,
        wrote: Rc<core::cell::RefCell<alloc::vec::Vec<Wrote>>>,
    }

    #[cfg(all(feature = "listen", feature = "app-link"))]
    impl FaceSession for SteppedSession {
        fn established(&self) -> bool {
            true
        }

        fn node(&self) -> Option<SessionZid> {
            None
        }

        fn dialled(&self) -> bool {
            false
        }

        fn end(&self) {
            self.wrote.borrow_mut().push(Wrote::Close);
        }

        fn tell_end(&self) {
            self.wrote.borrow_mut().push(Wrote::End);
        }

        fn left_to_step(&self) -> bool {
            self.elsewhere.get()
        }

        fn step_writes(&self) {
            self.wrote.borrow_mut().push(Wrote::Left);
        }

        fn close_reason(&self) -> Option<CloseReason> {
            None
        }

        #[cfg(feature = "resource-snapshot")]
        fn message_reading(&self) -> BuildMessageReading {
            BuildMessageReading::empty()
        }
    }

    /// The parts of a link its program steps: the link's facts are an [`ApartWire`]'s.
    #[cfg(all(feature = "listen", feature = "app-link"))]
    struct SteppedParts(SteppedSession, ApartParts);

    // SAFETY: the one thread of the test that made them reaches the parts.
    #[cfg(all(feature = "listen", feature = "app-link"))]
    unsafe impl FaceParts for SteppedParts {}

    #[cfg(all(feature = "listen", feature = "app-link"))]
    impl WireParts for SteppedParts {
        type Session = SteppedSession;

        #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
        type Count = Ended;

        fn link(&self) -> Option<LentLink<'_, SteppedSession>> {
            let facts = self.1.link()?.facts;
            Some(LentLink {
                session: &self.0,
                facts,
            })
        }
    }

    /// The end of a link its program steps, reached by another thread, is left to the program's step,
    /// which writes what was left before it first and then tells it once. An end reached on the step's
    /// own thread is told at once, and a step after it tells nothing. Turned red by an end told on the
    /// thread that holds the place (`close_held`), where the program takes nothing, or by a step that
    /// tells none (`SiteSend::write_left`).
    #[cfg(all(feature = "listen", feature = "app-link"))]
    #[test]
    fn an_end_reached_off_the_programs_step_is_told_by_the_step_behind_what_was_left_it() {
        let site = FaceSite::<crate::sync::Confined<TestOwner>, SteppedParts>::empty();
        let session = SteppedSession::default();
        let apart = held_parts(&Rc::new(Cell::new(0)), &Ended::default());
        assert!(site.hold(SteppedParts(session.clone(), apart)).is_none());
        let tell_end = || {
            site.facts().told_end.store(TOLD, Ordering::Relaxed);
            site.leave(NEXT_END);
        };
        let step = || {
            let send = site.hold_send().expect("the place holds the link");
            send.write_left();
        };
        let wrote = || core::mem::take(&mut *session.wrote.borrow_mut());

        session.elsewhere.set(true);
        let send = site.hold_send().expect("the place holds the link");
        tell_end();
        drop(send);
        assert!(wrote().is_empty(), "left by the holder");
        tell_end();
        assert!(wrote().is_empty(), "and by a teller that finds it free");

        session.elsewhere.set(false);
        step();
        assert_eq!(wrote(), [Wrote::Left, Wrote::End]);
        step();
        assert_eq!(wrote(), [Wrote::Left], "told once");

        tell_end();
        assert_eq!(wrote(), [Wrote::End], "at once on the step's own thread");
        step();
        assert_eq!(wrote(), [Wrote::Left], "and not again");
    }

    /// A link reads as told its end from the tell on, whoever holds its place, until the place's
    /// next link names its node, though the tell came as the place's last link had gone. Turned
    /// red by a tell marked by whoever writes the Close alone (`SiteWire::tell_end`), or a mark
    /// that outlives its link (`SiteFacts::forget_link`, `SiteFacts::tell_node`).
    #[cfg(feature = "listen")]
    #[test]
    fn a_link_reads_as_told_its_end_until_the_next_one_names_its_node() {
        type Site = FaceSite<crate::sync::Confined<TestOwner>, ApartParts>;
        let site = Site::empty();
        let held = held_parts(&Rc::new(Cell::new(0)), &Ended::default());
        assert!(site.hold(held).is_none());
        let own = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&own, None, None) };
        assert!(!placed.wire().told_end(), "CONTROL: not told yet");
        let inside = site.lend(|_| {
            placed.wire().tell_end();
            placed.wire().told_end()
        });
        assert_eq!(inside, Some(true), "while another holds the place");
        assert!(placed.wire().told_end());
        site.facts().forget_link();
        assert!(!placed.wire().told_end(), "it went with the link");

        placed.wire().tell_end();
        assert!(placed.wire().told_end(), "CONTROL: told late");
        let next = SessionZid::from_array([3; 16]);
        site.facts().tell_node(&next, false);
        assert!(!placed.wire().told_end(), "the next link is told nothing");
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
    fn a_placing_holds_its_place_for_either_kind() {
        a_placing_holds_its_place::<crate::sync::Confined<TestOwner>>();
        #[cfg(any(unix, windows))]
        a_placing_holds_its_place::<crate::sync::Shared>();
    }

    /// [`a_placing_holds_its_place_for_either_kind`] on a site of kind `K`.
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
            site.try_lend(|parts| parts.0.is_some()),
            Lend::Lent(true),
            "the parts the placing put in"
        );
        assert_eq!(
            site.lend(|_| site.try_hold_for_placing().is_none()),
            Some(true),
            "a placing's try inside the place's own lend finds it held"
        );
        // A close left while the placing holds the place goes with the parts it let go of.
        {
            let mut placing = site.hold_for_placing();
            site.close_or_next();
            assert!(site.holds_next(), "the close left to the placing");
            placing.empty();
        }
        assert!(!holds_parts(&site), "the placing let the parts go");
        assert_eq!(
            ended.load(Ordering::SeqCst),
            0,
            "and told no close of the link let go of"
        );
        assert!(!site.holds_next(), "nothing left after");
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
        assert!(site.hold_send().is_none(), "an empty place holds no send");
        assert!(site.hold(sent_parts(&aborted, &ended, &sent)).is_none());
        {
            let mut send = site.hold_send().expect("a free place is held");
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
        assert!(site.hold_send().is_none(), "and no send reaches them after");
        assert!(site.hold(sent_parts(&aborted, &ended, &sent)).is_none());
        // A let go left while a lend held the place, made as that lend let go.
        assert_eq!(site.lend(|_| site.empty_or_next()), Some(()));
        assert!(
            matches!(site.try_hold_send(), Lend::Empty),
            "a send after a let go left to a holder reaches no parts"
        );
        assert_eq!(sent.load(Ordering::SeqCst), 10, "and writes nothing");
    }

    /// A lend that waits and one that does not are one door: on a place that holds its parts both
    /// lend them, on an empty one neither runs its call, and a place found held is answered at once
    /// where the lend does not wait. Turned red by a door that answers a held place's parts, or one
    /// that calls on none (`FaceSite::lend_where`).
    #[test]
    fn a_lend_told_whether_to_wait_lends_and_answers_an_empty_or_a_held_place() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        for waits in [true, false] {
            assert_eq!(site.lend_where(waits, |_| ()), Lend::Empty);
        }
        assert!(site
            .hold(sent_parts(&aborted, &ended, &Ended::default()))
            .is_none());
        for waits in [true, false] {
            assert_eq!(site.lend_where(waits, |_| 7), Lend::Lent(7));
            let inside = site.lend_where(waits, |_| site.lend_where(false, |_| ()));
            assert_eq!(inside, Lend::Lent(Lend::Held), "held by the lend it is in");
        }
    }

    /// The read lets its link go with a send holding the place: it forgets the link's facts at once,
    /// on its own thread, and the send that makes the let go as it lets go of the place writes the
    /// write counts alone, none of the read's facts, which the read may be telling again meanwhile on
    /// another thread. Turned red by a holder that writes the read's facts as it lets the parts go
    /// (`FaceSite::carry_out`), one that leaves a write owed past the parts, or a let go that
    /// leaves the read's facts to that holder (`FaceSite::empty_or_next`).
    #[test]
    fn a_holder_that_lets_the_parts_go_writes_none_of_the_reads_facts() {
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        assert!(site.hold(held_parts(&aborted, &ended)).is_none());
        let (last, next) = (
            SessionZid::from_array([5; 16]),
            SessionZid::from_array([6; 16]),
        );
        site.facts().tell_node(&last, false);
        #[cfg(wz_link_owes)]
        assert!(
            site.facts().wrote(site.facts().write_mark(), true),
            "CONTROL: the link owes a write"
        );
        let inside = site.lend(|_| {
            site.empty_or_next();
            let forgot = site.facts().node();
            // What the read tells while the holder still has the place.
            site.facts().tell_node(&next, false);
            (forgot, site.holds_next())
        });
        assert_eq!(
            inside,
            Some((None, true)),
            "the read forgot the link's node at once, the parts left to the holder"
        );
        assert!(!holds_parts(&site), "the holder let the parts go");
        #[cfg(wz_link_owes)]
        assert!(!site.facts().owes_write(), "and the write owed with them");
        assert_eq!(
            site.facts().node(),
            Some(next),
            "and wrote nothing of the read's facts"
        );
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
            waits_for_place: false,
            waits_for_room: false,
            reads_stopped: false,
            close_word: CloseReason::word_of(Some(CloseReason::Expired)),
            peer_closed: true,
            refused_answer: true,
            answers_anew: true,
        });
        site.facts().tell_node(&node, false);
        assert!(at.holds_input(), "the input the read told");
        assert!(at.established(), "the establishment the read told");
        assert_eq!(at.close_reason(), Some(CloseReason::Expired));
        assert!(at.closed_by_peer(), "the peer's Close the read told");
        assert!(at.refused_answer(), "the refused answer the read told");
        assert!(at.answers_anew(), "the second dial the read told");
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
            told: Ended::default(),
        };
        assert_eq!(wire(true, true).look(), WireLook::HoldsInput);
        #[cfg(wz_link_owes)]
        assert_eq!(wire(false, true).look(), WireLook::OwesWrite);
        assert_eq!(wire(false, false).look(), WireLook::Quiet);
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let row = OnSite::new(&site, Rc::new(HeldEnd::default()));
        // SAFETY: the row outlives every read of the link.
        let placed = unsafe { PlacedLink::new(&row, None, None) };
        let at = placed.wire();
        assert_eq!(at.look(), WireLook::Quiet, "an empty place looks quiet");
        let parts = ApartParts(Some(wire(true, true)), Ended::default());
        assert!(site.hold(parts).is_none());
        assert_eq!(
            at.look(),
            WireLook::Quiet,
            "a link its read told nothing of looks quiet, whatever its wire says"
        );
        let facts = site.facts();
        #[cfg(wz_link_owes)]
        {
            facts.wrote(facts.write_mark(), true);
            assert_eq!(at.look(), WireLook::OwesWrite, "a write left owed");
            assert_eq!(
                site.lend(|_| at.look()),
                Some(WireLook::OwesWrite),
                "looked at inside the place's own lend too"
            );
        }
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
        #[cfg(wz_link_owes)]
        facts.wrote(facts.write_mark(), false);
        facts.tell(ReadFacts::default());
        assert_eq!(
            at.look(),
            WireLook::Quiet,
            "the owed write drained, and nothing held"
        );
    }

    /// The wait a placing tells is read back off the facts until the place is cleared or the
    /// link's pump goes; a link told with no wait, or with a handle the word has no room for,
    /// reads as one in its own loop, and a place never told as none. Turned red by a wait left
    /// past the clear (`SiteFacts::clear`) or the pump's end (`SiteFacts::end_wait`), by a link
    /// in its own loop read as no link (`WAIT_OWN_LOOP`), or by a wait cut to one of its two
    /// words (`SiteFacts::write_wait`).
    #[test]
    fn a_placed_links_wait_is_read_off_its_facts_until_the_place_is_cleared() {
        use crate::session_drive::WaitOn;
        let facts = SiteFacts::new();
        assert_eq!(facts.wait(), None, "CONTROL: nothing told");
        assert_eq!(facts.placed_wait(), PlacedWait::None, "CONTROL: no link");
        let wide = WaitOn::AppLink((1 << 40) | 9);
        facts.tell_wait(Some(wide));
        assert_eq!(facts.wait(), Some(wide), "both words read back");
        assert_eq!(facts.placed_wait(), PlacedWait::On(wide));
        facts.end_wait();
        assert_eq!(facts.placed_wait(), PlacedWait::None, "the pump went");
        facts.tell_wait(Some(wide));
        facts.tell_wait(Some(WaitOn::Socket(5)));
        assert_eq!(
            facts.wait(),
            Some(WaitOn::Socket(5)),
            "a told wait replaces the last"
        );
        facts.clear();
        assert_eq!(facts.wait(), None, "the link went with its wait");
        facts.tell_wait(Some(WaitOn::AppLink(1 << 61)));
        assert_eq!(facts.wait(), None, "no room for the handle: no wait");
        assert_eq!(facts.placed_wait(), PlacedWait::OwnLoop, "looked at again");
        facts.tell_wait(Some(WaitOn::Wake(3)));
        facts.tell_wait(None);
        assert_eq!(facts.wait(), None, "a link with no wait");
        assert_eq!(facts.placed_wait(), PlacedWait::OwnLoop, "in its own loop");
        facts.clear();
        assert_eq!(
            facts.placed_wait(),
            PlacedWait::None,
            "cleared from its own loop too"
        );
    }

    /// What a row gives the wait is read off its facts alone: nothing for a row whose link was
    /// never placed or whose pump went, a look again for a link in its own loop, and otherwise
    /// its input's entry named by its row, for its room as well where it owes a write, or no entry
    /// where it holds input or waits for a buffer. Turned red by a row with no link read as one in
    /// its own loop (`row_wait`), a look read off anything but the facts (`look_of`), or an
    /// entry its row does not name (`FaceEntry::of`).
    #[test]
    fn a_rows_wait_entry_is_read_off_its_facts_alone() {
        use crate::session_drive::WaitOn;
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let row = OnSite::new(&site, Rc::new(HeldEnd::default()));
        assert_eq!(row_wait(&row, 2), None, "CONTROL: no link placed");
        let facts = site.facts();
        facts.tell_wait(None);
        assert_eq!(
            row_wait(&row, 2),
            Some(FaceEntry::OwnLoop),
            "a link in its own loop"
        );
        facts.tell_wait(Some(WaitOn::Socket(7)));
        let entry = |on: LinkWait| FaceEntry::Wait {
            on: on.of_face(2),
            #[cfg(wz_link_steps)]
            left_ms: None,
        };
        assert_eq!(
            row_wait(&row, 2),
            Some(entry(LinkWait::input(WaitOn::Socket(7))))
        );
        #[cfg(wz_link_owes)]
        {
            facts.wrote(facts.write_mark(), true);
            assert_eq!(
                row_wait(&row, 2),
                Some(entry(LinkWait::input_or_room(WaitOn::Socket(7)))),
                "a write left owed: its room too"
            );
        }
        facts.tell(ReadFacts {
            waits_for_buffer: true,
            ..ReadFacts::default()
        });
        assert_eq!(row_wait(&row, 2), Some(FaceEntry::Unnamed));
        facts.tell(ReadFacts {
            holds_input: true,
            ..ReadFacts::default()
        });
        assert_eq!(row_wait(&row, 2), Some(FaceEntry::Holds));
        facts.end_wait();
        assert_eq!(
            row_wait(&row, 2),
            None,
            "the pump went, whatever its facts say"
        );
    }

    /// A link whose pump went holds no input a read can take, told or sorted for it, so what asks
    /// whether a read finds any and the read's own wait, which passes the row over, answer alike:
    /// an open that reads what its links hold makes no read that waits for it. What else was told of
    /// the link stays. CONTROL: it held some. Turned red by a word or a sort left as it was told
    /// (`SiteFacts::end_wait`).
    #[test]
    fn a_link_whose_pump_went_holds_no_input_to_read() {
        let facts = SiteFacts::new();
        let held = ReadFacts {
            holds_input: true,
            ..ReadFacts::STANDING
        };
        facts.tell_wait(Some(crate::session_drive::WaitOn::Socket(7)));
        facts.tell(held);
        #[cfg(feature = "udp-listen")]
        {
            facts.hear_sorted();
            facts.tell_sorted();
        }
        assert_eq!(facts.read(), held, "CONTROL");
        facts.end_wait();
        assert_eq!(facts.read(), ReadFacts::STANDING);
        #[cfg(feature = "udp-listen")]
        {
            facts.tell_sorted();
            assert_eq!(facts.read(), ReadFacts::STANDING, "sorted for no reader");
        }
    }

    /// Input another link's read sorted for the link reads as input the link holds until a step of
    /// the link's read takes the tell, whatever the read tells of the link meanwhile: a step that
    /// ends as the input is sorted tells it took none. A place that holds no link hears of none, so
    /// a tell that outlives its link leaves nothing to read. Turned red by a tell kept in the
    /// read's word (`SiteFacts::tell`), by a take that leaves the tell (`SiteFacts::take_sorted`),
    /// and by a tell heard with no link placed or past its link (`SiteFacts::tell_sorted`,
    /// `SiteFacts::clear`).
    #[cfg(feature = "udp-listen")]
    #[test]
    fn input_sorted_for_a_link_reads_as_held_until_its_step_takes_the_tell() {
        let facts = SiteFacts::new();
        facts.tell_sorted();
        assert!(!facts.read().holds_input, "no link hears it");
        facts.hear_sorted();
        assert!(!facts.read().holds_input, "nothing sorted yet");
        facts.tell_sorted();
        assert!(facts.read().holds_input);
        facts.tell(ReadFacts::default());
        assert!(
            facts.read().holds_input,
            "a step that took none leaves what was sorted as it ended"
        );
        facts.take_sorted();
        assert!(!facts.read().holds_input, "the next step took it");
        facts.tell_sorted();
        assert!(facts.read().holds_input, "and the next sort is told anew");
        facts.clear();
        facts.tell_sorted();
        assert!(!facts.read().holds_input, "the link went before the tell");
    }

    /// A buffer given back marks a link whose read told it waits for one, and none else: the
    /// marked link reads as holding input, not waiting, so a look reads it at once and a step's
    /// report is due at once, until its read tells anew. CONTROL: a link that holds input or waits
    /// for room is not marked, and a mark made is made once. Turned red by a mark that does not
    /// reach what the read's word reads (`ReadFacts::of_word`), one set on a link that waits for no
    /// buffer, or a word told after the mark that keeps it (`SiteFacts::tell`).
    #[test]
    fn a_buffer_given_back_makes_a_link_waiting_for_one_hold_input() {
        let facts = SiteFacts::new();
        assert!(
            !facts.buffer_back(),
            "CONTROL: nothing told, nothing marked"
        );
        for told in [
            ReadFacts {
                holds_input: true,
                ..ReadFacts::default()
            },
            ReadFacts {
                waits_for_room: true,
                ..ReadFacts::default()
            },
        ] {
            facts.tell(told);
            assert!(
                !facts.buffer_back(),
                "CONTROL: {told:?} waits for no buffer"
            );
            assert_eq!(facts.read(), told, "CONTROL: and reads as told");
        }
        let waits = ReadFacts {
            established: true,
            waits_for_buffer: true,
            ..ReadFacts::default()
        };
        facts.tell(waits);
        assert!(facts.buffer_back(), "a link waiting for a buffer is marked");
        assert!(!facts.buffer_back(), "once");
        assert_eq!(
            facts.read(),
            ReadFacts {
                holds_input: true,
                waits_for_buffer: false,
                ..waits
            },
            "and reads as holding input, waiting for none"
        );
        facts.tell(waits);
        assert_eq!(facts.read(), waits, "until its read tells anew");
    }

    /// What a step tells is compared as words: a link's session moves with its establishment and with
    /// each Close and with nothing else, a wait for a buffer begins where none stood, and a turn
    /// that changes nothing leaves the word as it stands, a buffer given back since included.
    /// CONTROL: a turn that changes the word takes the mark of that buffer with it, as a tell does.
    /// Turned red by a fact left out of the bits compared, or by a tell of an unchanged word.
    #[test]
    fn a_step_tells_what_it_changed() {
        let up = ReadFacts {
            established: true,
            ..ReadFacts::default()
        };
        let facts = SiteFacts::new();
        let step = facts.step(up);
        assert!(step.moves_link() && step.establishes());
        facts.tell_step(step);
        assert_eq!(facts.read(), up);
        let same = facts.step(up);
        assert!(!same.moves_link() && !same.establishes() && !same.begins_buffer_wait());
        for (told, moves) in [
            (
                ReadFacts {
                    holds_input: true,
                    ..up
                },
                false,
            ),
            (
                ReadFacts {
                    waits_for_room: true,
                    ..up
                },
                false,
            ),
            (
                ReadFacts {
                    reads_stopped: true,
                    ..up
                },
                false,
            ),
            (
                ReadFacts {
                    waits_for_place: true,
                    ..up
                },
                false,
            ),
            (
                ReadFacts {
                    waits_for_buffer: true,
                    ..up
                },
                false,
            ),
            (
                ReadFacts {
                    close_word: 1,
                    ..up
                },
                true,
            ),
            (
                ReadFacts {
                    peer_closed: true,
                    ..up
                },
                true,
            ),
            (ReadFacts::default(), true),
        ] {
            let step = facts.step(told);
            assert_eq!(step.moves_link(), moves, "{told:?}");
            assert!(!step.establishes(), "{told:?}");
            assert_eq!(step.begins_buffer_wait(), told.waits_for_buffer, "{told:?}");
        }
        let waits = ReadFacts {
            waits_for_buffer: true,
            ..up
        };
        facts.tell_step(facts.step(waits));
        let again = facts.step(waits);
        assert!(!again.begins_buffer_wait(), "it waited before");
        assert!(facts.buffer_back(), "given back beside the step");
        facts.tell_step(again);
        assert!(facts.read().holds_input, "the buffer given back stays told");
        assert!(facts.step(waits).begins_buffer_wait(), "a wait after it");
        facts.tell_step(facts.step(waits));
        assert_eq!(facts.read(), waits, "CONTROL: a word changed is told whole");
        assert!(!ReadTurn::default().moves_link(), "no link");
    }

    /// A link told up ahead of the step that establishes it reads established at once, and the
    /// first step told after it moves the link whatever that step came to: established, with
    /// nothing else to say, or not. No step after that one does. CONTROL: the same steps of a link
    /// told up by its read move it once, as it is established. Turned red by a word told ahead that
    /// reads as the read's own (`SiteFacts::tells_standing`), after which no look would follow the
    /// step.
    #[cfg(feature = "listen")]
    #[test]
    fn a_link_told_up_ahead_is_moved_by_the_step_after() {
        for came_up in [true, false] {
            let after = ReadFacts {
                established: came_up,
                ..ReadFacts::default()
            };
            let facts = SiteFacts::new();
            facts.tell_ahead();
            assert!(facts.read().established, "told before the step");
            assert!(!facts.tells_standing(), "and not by the read");
            let step = facts.step(after);
            assert!(step.is_change() && step.moves_link(), "{came_up}");
            assert!(!step.establishes(), "it was told established");
            facts.tell_step(step);
            assert_eq!(facts.read(), after);
            assert_eq!(facts.tells_standing(), came_up);
            assert!(!facts.step(after).is_change(), "CONTROL: told once");
        }
    }

    /// A link told up ahead keeps what its placing said of its stack's timer, and does not rest
    /// until the step after is told: its entry is asked for the timer where the stack keeps one and
    /// only there. Turned red by a tell ahead that writes the wait's words anew
    /// (`SiteFacts::write_wait`), or by one that reads as rest (`SiteFacts::stands_at_rest`).
    #[cfg(all(wz_link_steps, feature = "listen"))]
    #[test]
    fn a_link_told_up_ahead_keeps_the_word_of_its_stacks_timer() {
        for timed in [true, false] {
            let facts = SiteFacts::new();
            facts.tell_wait(Some(crate::session_drive::WaitOn::Socket(3)));
            if !timed {
                facts.tell_untimed();
            }
            facts.tell_ahead();
            assert_eq!(facts.keeps_timer(), timed);
            assert!(!facts.stands_at_rest(), "the step after is owed");
            facts.tell(ReadFacts::STANDING);
            assert_eq!(facts.keeps_timer(), timed);
            assert_eq!(facts.stands_at_rest(), !timed);
        }
    }

    /// Every fact a read tells is read back as it was told, each Close by the session's own word
    /// of it and read as the reason that word names, and a word told over another replaces it
    /// whole. The one word that says a link stands says it of no other facts. Turned red by a word
    /// that shares a bit between two facts, a Close word cut or moved in the read's word, or a
    /// `tells_standing` that reads one bit of it.
    #[test]
    fn a_reads_word_holds_every_fact_it_was_told() {
        let facts = SiteFacts::new();
        assert_eq!(facts.read(), ReadFacts::default(), "CONTROL: nothing told");
        assert_eq!(facts.read().close_reason(), None, "CONTROL: no Close told");
        // Every word the session gives a reason, and none.
        for close_word in 0..=8u64 {
            let reason = CloseReason::of_word(close_word);
            assert_eq!(reason.is_some(), close_word != 0, "word {close_word}");
            for bits in 0..512u32 {
                let told = ReadFacts {
                    refused_answer: bits & 128 != 0,
                    answers_anew: bits & 256 != 0,
                    established: bits & 1 != 0,
                    holds_input: bits & 2 != 0,
                    waits_for_buffer: bits & 4 != 0,
                    waits_for_room: bits & 8 != 0,
                    reads_stopped: bits & 16 != 0,
                    peer_closed: bits & 32 != 0,
                    waits_for_place: bits & 64 != 0,
                    close_word,
                };
                facts.tell(told);
                assert_eq!(facts.read(), told);
                assert_eq!(facts.read().close_reason(), reason, "{reason:?}");
                assert_eq!(
                    facts.tells_standing(),
                    told == ReadFacts::STANDING,
                    "{told:?}"
                );
            }
        }
        facts.tell(ReadFacts::default());
        assert_eq!(
            facts.read(),
            ReadFacts::default(),
            "a word told over another"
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
        type Session = ApartWire;

        #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
        type Count = Ended;

        fn link(&self) -> Option<LentLink<'_, ApartWire>> {
            None
        }
    }

    /// The parts numbered `number`, counting their drops in `dropped`, made as a placement makes
    /// them.
    fn numbered(number: u32, dropped: &Ended) -> impl FnOnce() -> NumberedParts {
        let dropped = Ended::clone(dropped);
        move || NumberedParts { number, dropped }
    }

    /// Parts a placing makes in the place are the ones read from it, and the parts it held before
    /// go once, as the parts placed go once the place is emptied; the facts the read told of the
    /// last link go with it. Turned red by `SitePlacing::fill` that leaves the last parts in the
    /// place, drops them twice or not at all, or keeps the last link's facts.
    #[test]
    fn parts_made_in_the_place_retire_the_last_once_and_are_the_ones_read() {
        let (first, second) = (Ended::default(), Ended::default());
        let site = FaceSite::<crate::sync::Confined<TestOwner>, NumberedParts>::empty();
        let number = |site: &FaceSite<_, NumberedParts>| site.lend(|parts| parts.number);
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
        type Session = ApartWire;

        #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
        type Count = Ended;

        fn link(&self) -> Option<LentLink<'_, ApartWire>> {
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
        let trying = |found: &Ended| TryingParts {
            site: &site,
            found: Ended::clone(found),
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
    #[cfg(wz_link_owes)]
    #[test]
    fn a_send_tells_its_place_what_it_left_owed_as_it_lets_go() {
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let owing = |owes| {
            ApartParts(
                Some(ApartWire {
                    holds: false,
                    owes,
                    finished: false,
                    aborted: Rc::new(Cell::new(0)),
                    ended: Ended::default(),
                    told: Ended::default(),
                }),
                Ended::default(),
            )
        };
        assert!(site.hold(owing(true)).is_none());
        assert!(
            !site.facts().owes_write(),
            "CONTROL: a link given to the place owes nothing yet"
        );
        {
            let _send = site.hold_send().expect("a free place is held");
        }
        assert!(site.facts().owes_write(), "the write the send left owed");
        assert!(site.hold(owing(false)).is_some());
        assert!(
            !site.facts().owes_write(),
            "a new link owes nothing of the last"
        );
        site.facts().wrote(site.facts().write_mark(), true);
        {
            let _send = site.hold_send().expect("a free place is held");
        }
        assert!(
            !site.facts().owes_write(),
            "a send that left nothing owed drained what was owed as it began"
        );
    }

    /// Parts whose link's reader is woken by `.1`, with the count a test's send adds to.
    struct ReadParts(ApartWire, core::task::Waker, Ended);

    // SAFETY: as for `ApartParts`.
    unsafe impl FaceParts for ReadParts {}

    impl WireParts for ReadParts {
        type Session = ApartWire;

        #[cfg(any(feature = "resource-snapshot", feature = "link-loss-count"))]
        type Count = Ended;

        fn link(&self) -> Option<LentLink<'_, ApartWire>> {
            Some(LentLink {
                session: &self.0,
                facts: &self.0,
            })
        }

        fn reader(&self) -> Option<&core::task::Waker> {
            Some(&self.1)
        }

        #[cfg(not(wz_link_owes))]
        fn tell_rest(&self) {
            if self.0.owes {
                self.1.wake_by_ref();
            }
        }

        const TELLS_READER: bool = true;
    }

    impl SendParts for ReadParts {
        type Tx = Ended;

        fn tx(&mut self) -> &mut Ended {
            &mut self.2
        }
    }

    /// A send that leaves its link owing a write wakes the link's reader, once for each time the
    /// link comes to owe: not while it holds the place, not where the link owed already, not
    /// where nothing is left owed, and not for a hold that wrote nothing. A close made by the
    /// place's holder, which writes the link, wakes it too. Turned red by a write owed that wakes no
    /// reader (`tell_parts`), a close that tells none (`close_held`), or a write owed told each time
    /// (`SiteFacts::wrote`).
    #[cfg(wz_link_owes)]
    #[test]
    fn a_write_left_owed_wakes_the_links_reader_once() {
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ReadParts>::empty();
        let told = alloc::sync::Arc::new(WakeTally(core::sync::atomic::AtomicU32::new(0)));
        let wakes = || told.0.load(Ordering::SeqCst);
        let owing = |owes| {
            ReadParts(
                ApartWire {
                    holds: false,
                    owes,
                    finished: false,
                    aborted: Rc::new(Cell::new(0)),
                    ended: Ended::default(),
                    told: Ended::default(),
                },
                core::task::Waker::from(alloc::sync::Arc::clone(&told)),
                Ended::default(),
            )
        };
        let send = |before: u32| {
            let held = site.hold_send().expect("a free place is held");
            assert_eq!(wakes(), before, "nothing told before the send is over");
            drop(held);
        };
        let drained = || site.facts().wrote(site.facts().write_mark(), false);
        assert!(site.hold(owing(false)).is_none());
        send(0);
        assert_eq!(wakes(), 0, "CONTROL: a send that left nothing owed");
        assert!(site.hold(owing(true)).is_some());
        assert!(site.lend(|_| ()).is_some());
        assert_eq!(wakes(), 0, "CONTROL: a hold that wrote nothing");
        send(0);
        assert_eq!(wakes(), 1, "the write the send left owed");
        send(1);
        assert_eq!(wakes(), 1, "a link that owed already");
        drained();
        send(1);
        assert_eq!(wakes(), 2, "a link that came to owe again");
        drained();
        assert!(site.lend(|_| site.close_or_next()).is_some());
        assert_eq!(wakes(), 3, "the close its holder made");
    }

    /// Each holder of the place has the parts it held tell of the rest it left in their link, as it lets
    /// go and while it holds the place still: a lend, a send held as a value, one that waited for no
    /// longer than its time, and the placing of a link. CONTROL: a place that holds no parts tells of
    /// none. Turned red by a let go that asks the parts nothing (`FaceSite::let_go_here`).
    #[cfg(not(wz_link_owes))]
    #[test]
    fn each_let_go_of_the_place_has_its_parts_tell_of_the_rest() {
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ReadParts>::empty();
        let told = alloc::sync::Arc::new(WakeTally(core::sync::atomic::AtomicU32::new(0)));
        let tells = || told.0.swap(0, Ordering::SeqCst);
        assert!(site.hold_send().is_none(), "CONTROL: no parts");
        assert!(site.lend(|_| ()).is_none(), "CONTROL: no parts");
        assert_eq!(tells(), 0, "CONTROL: a place that holds none");
        let parts = ReadParts(
            ApartWire {
                holds: false,
                owes: true,
                finished: false,
                aborted: Rc::new(Cell::new(0)),
                ended: Ended::default(),
                told: Ended::default(),
            },
            core::task::Waker::from(alloc::sync::Arc::clone(&told)),
            Ended::default(),
        );
        assert!(site.hold(parts).is_none());
        assert_eq!(tells(), 1, "the placing");
        assert!(site.lend(|_| ()).is_some());
        assert_eq!(tells(), 1, "a lend");
        let send = site.hold_send().expect("a free place is held");
        assert_eq!(tells(), 0, "CONTROL: held still");
        drop(send);
        assert_eq!(tells(), 1, "a send held as a value");
        let Lend::Lent(send) = site.hold_send_within(0) else {
            panic!("a free place is held");
        };
        drop(send);
        assert_eq!(tells(), 1, "a send that waited within its time");
    }

    /// A read that found its link's place held leaves a tell, which wakes the link's reader as the
    /// holder lets go, not before; one left on a free place wakes it at once; each wakes it once.
    /// Turned red by a tell its holder does not carry out (`NEXT_TELL` left out of
    /// `NEXT_CARRIED`, or `carry_out` waking no reader for it), or a tell carried again by the
    /// next holder (left in the word after it was made). So for a kind of a lock of the value's
    /// own, the one a tell is asked of.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_tell_left_while_the_place_is_held_wakes_the_reader_as_it_lets_go() {
        let site = FaceSite::<crate::sync::Shared, ReadParts>::empty();
        let told = alloc::sync::Arc::new(WakeTally(core::sync::atomic::AtomicU32::new(0)));
        let wakes = || told.0.load(Ordering::SeqCst);
        let parts = ReadParts(
            ApartWire {
                holds: false,
                owes: false,
                finished: false,
                aborted: Rc::new(Cell::new(0)),
                ended: Ended::default(),
                told: Ended::default(),
            },
            core::task::Waker::from(alloc::sync::Arc::clone(&told)),
            Ended::default(),
        );
        assert!(site.hold(parts).is_none());
        {
            let send = site.hold_send().expect("a free place is held");
            let tried = site.try_hold_send();
            assert!(
                matches!(tried, Lend::Held),
                "CONTROL: a read that tries the place finds it held"
            );
            drop(tried);
            site.tell_reader_or_next();
            assert_eq!(wakes(), 0, "nothing told while the holder holds the place");
            drop(send);
        }
        assert_eq!(wakes(), 1, "the reader woken as the holder let go");
        site.tell_reader_or_next();
        assert_eq!(
            wakes(),
            2,
            "a tell left on a free place wakes the reader at once"
        );
        {
            let _send = site.hold_send().expect("a free place is held");
        }
        assert_eq!(wakes(), 2, "a tell made once is not made again");
    }

    /// A reader that tries the place of its link as it is woken, and tells its holder again where it
    /// finds it held yet: what a walk that waits for the place does each time it wakes.
    #[cfg(any(unix, windows))]
    struct TellsAgain {
        site: alloc::sync::Weak<FaceSite<crate::sync::Shared, ReadParts>>,
        wakes: core::sync::atomic::AtomicU32,
        /// The wakes that found the place held.
        held: core::sync::atomic::AtomicU32,
    }

    #[cfg(any(unix, windows))]
    impl alloc::task::Wake for TellsAgain {
        fn wake(self: alloc::sync::Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &alloc::sync::Arc<Self>) {
            /// The wakes after which a reader woken without end tells no more.
            const MOST: u32 = 8;
            let wakes = self.wakes.fetch_add(1, Ordering::SeqCst) + 1;
            let site = self.site.upgrade();
            if wakes < MOST && site.is_some_and(|site| site.tell_reader_if_held()) {
                self.held.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    /// The holder a tell was left with wakes the reader once the place is free, and once: a reader
    /// that tells the holder again where it finds the place held has nobody to tell. So whether the
    /// place holds the link's parts or lets go of them with the tell, by the holder of a send as by
    /// that of a placing.
    /// Turned red by a tell carried out under the hold (`FaceSite::carry_left`), which brings the
    /// two round again for as long as the reader waits, or by a waker that outlives the let go.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_tell_wakes_the_reader_once_the_place_is_free_and_not_under_the_hold() {
        for (parts_go, placing) in [(false, false), (true, false), (false, true), (true, true)] {
            let site = alloc::sync::Arc::new(FaceSite::<crate::sync::Shared, ReadParts>::empty());
            let reader = alloc::sync::Arc::new(TellsAgain {
                site: alloc::sync::Arc::downgrade(&site),
                wakes: core::sync::atomic::AtomicU32::new(0),
                held: core::sync::atomic::AtomicU32::new(0),
            });
            let mut parts = read_parts(&alloc::sync::Arc::new(WakeTally(
                core::sync::atomic::AtomicU32::new(0),
            )));
            parts.1 = core::task::Waker::from(alloc::sync::Arc::clone(&reader));
            assert!(site.hold(parts).is_none());
            let leave = || {
                assert!(site.tell_reader_if_held(), "CONTROL: the place is held");
                if parts_go {
                    site.empty_or_next();
                }
                assert_eq!(reader.wakes.load(Ordering::SeqCst), 0, "CONTROL");
            };
            if placing {
                let held = site.hold_for_placing();
                leave();
                drop(held);
            } else {
                let held = site.hold_send().expect("a free place is held");
                leave();
                drop(held);
            }
            let (wakes, held) = (&reader.wakes, &reader.held);
            assert_eq!(
                (wakes.load(Ordering::SeqCst), held.load(Ordering::SeqCst)),
                (1, 0),
                "wakes, and those that found the place held: parts go {parts_go}, placing {placing}"
            );
            // The waker rung past the release goes within the let go, so none of the holder's
            // outlives the borrow of the place: the test's and the place's own are left.
            assert_eq!(alloc::sync::Arc::strong_count(&reader), 2, "no waker kept");
            assert_eq!(holds_read_parts(&site), !parts_go, "CONTROL");
        }
    }

    /// A read that owes something asks whether a holder has the place: one found held keeps a tell,
    /// which wakes the reader as the holder lets go, and one found free is left free with nobody
    /// woken, so the read that waits for its link's room is not brought back at once. Turned red by
    /// a tell carried out where the place is free, a free place kept held, or a held one answered
    /// as free (`FaceSite::tell_reader_if_held`).
    #[cfg(any(unix, windows))]
    #[test]
    fn a_read_that_owes_leaves_a_tell_only_with_a_holder() {
        let site = FaceSite::<crate::sync::Shared, ReadParts>::empty();
        let told = alloc::sync::Arc::new(WakeTally(core::sync::atomic::AtomicU32::new(0)));
        let wakes = || told.0.load(Ordering::SeqCst);
        assert!(site.hold(read_parts(&told)).is_none());
        assert!(!site.tell_reader_if_held(), "a free place has no holder");
        assert_eq!(wakes(), 0, "nobody woken for a free place");
        {
            let send = site.hold_send().expect("the place is free still");
            assert!(site.tell_reader_if_held(), "a send holds the place");
            assert_eq!(wakes(), 0, "nothing told while the holder holds the place");
            drop(send);
        }
        assert_eq!(wakes(), 1, "the reader woken as the holder let go");
    }

    /// Parts of a link whose reader `told` counts, held together.
    #[cfg(any(unix, windows))]
    fn read_parts(told: &alloc::sync::Arc<WakeTally>) -> ReadParts {
        ReadParts(
            ApartWire {
                holds: false,
                owes: false,
                finished: false,
                aborted: Rc::new(Cell::new(0)),
                ended: Ended::default(),
                told: Ended::default(),
            },
            core::task::Waker::from(alloc::sync::Arc::clone(told)),
            Ended::default(),
        )
    }

    /// A tell left while the place, which holds no parts, is held on this thread (as a send that
    /// finds no parts holds it), and the wakes of the reader `told` counts as that hold lets go.
    #[cfg(any(unix, windows))]
    fn wakes_of_a_tell_on_the_empty_place(
        site: &FaceSite<crate::sync::Shared, ReadParts>,
        told: &WakeTally,
    ) -> u32 {
        let before = told.0.load(Ordering::SeqCst);
        {
            let placing = site.hold_for_placing();
            site.tell_reader_or_next();
            assert_eq!(
                told.0.load(Ordering::SeqCst),
                before,
                "nothing told while the place is held"
            );
            drop(placing);
        }
        told.0.load(Ordering::SeqCst) - before
    }

    /// Whether `site`'s place holds parts, found with no wait.
    #[cfg(any(unix, windows))]
    fn holds_read_parts(site: &FaceSite<crate::sync::Shared, ReadParts>) -> bool {
        site.place
            .try_with_place(|place| parts_in(place).is_some())
            .unwrap_or(true)
    }

    /// The parts of a link let go of by the holder of their place, which a let go found held
    /// (`FaceSite::empty_or_next`), leave the place the reader they gave: a tell left while the
    /// place is held empty wakes it as the hold lets go. The CONTROL is a place that never held
    /// parts nor was told a reader, whose tell wakes nobody. Turned red by a let go that keeps no
    /// reader (`FaceSite::parts_go` from `FaceSite::carry_out`) or a tell on an empty place that
    /// wakes none (`FaceSite::carry_out`).
    #[cfg(any(unix, windows))]
    #[test]
    fn parts_a_holder_let_go_of_leave_their_reader_in_the_place() {
        let told = alloc::sync::Arc::new(WakeTally(core::sync::atomic::AtomicU32::new(0)));
        let site = FaceSite::<crate::sync::Shared, ReadParts>::empty();
        assert_eq!(
            wakes_of_a_tell_on_the_empty_place(&site, &told),
            0,
            "CONTROL: a place that never knew a reader wakes nobody"
        );
        assert!(site.hold(read_parts(&told)).is_none());
        {
            let send = site.hold_send().expect("a free place is held");
            site.empty_or_next();
            assert!(site.holds_next(), "the let go left to the send");
            drop(send);
        }
        assert!(
            !holds_read_parts(&site),
            "the send's let go let the parts go"
        );
        assert_eq!(wakes_of_a_tell_on_the_empty_place(&site, &told), 1);
    }

    /// The parts a placing lets go of leave the place the reader they gave, as a holder's let go
    /// does. Turned red by a placing's let go that keeps no reader (`SitePlacing::empty`).
    #[cfg(any(unix, windows))]
    #[test]
    fn parts_a_placing_let_go_of_leave_their_reader_in_the_place() {
        let told = alloc::sync::Arc::new(WakeTally(core::sync::atomic::AtomicU32::new(0)));
        let site = FaceSite::<crate::sync::Shared, ReadParts>::empty();
        assert!(site.hold(read_parts(&told)).is_none());
        site.hold_for_placing().empty();
        assert!(!holds_read_parts(&site), "the placing let the parts go");
        assert_eq!(wakes_of_a_tell_on_the_empty_place(&site, &told), 1);
    }

    /// A tell left while a placing holds the place wakes the reader as the placing lets go, once,
    /// though the placing let the link go or put another in meanwhile: what waits for the place, a
    /// close's walk or the thread that keeps the groups, is told by nothing else. CONTROL: a let go
    /// of the parts left in the same hold is not made of the link put in after. Turned red by a
    /// placing that lets a tell go with what was left to the last link (`FaceSite::forget_left`).
    #[cfg(any(unix, windows))]
    #[test]
    fn a_tell_outlives_the_link_a_placing_lets_go_of_or_replaces() {
        for (empties, fills) in [(true, false), (false, true), (true, true)] {
            let told = alloc::sync::Arc::new(WakeTally(core::sync::atomic::AtomicU32::new(0)));
            let wakes = || told.0.load(Ordering::SeqCst);
            let site = FaceSite::<crate::sync::Shared, ReadParts>::empty();
            assert!(site.hold(read_parts(&told)).is_none());
            let mut placing = site.hold_for_placing();
            assert!(site.tell_reader_if_held(), "CONTROL: the place is held");
            site.empty_parts_or_next();
            if empties {
                placing.empty();
            }
            if fills {
                placing.fill(|| read_parts(&told));
            }
            assert_eq!(wakes(), 0, "nothing told while the placing holds the place");
            drop(placing);
            assert_eq!(wakes(), 1, "empties {empties}, fills {fills}");
            assert_eq!(holds_read_parts(&site), fills, "CONTROL");
            drop(site.hold_send());
            assert_eq!(wakes(), 1, "a tell made once is not made again");
        }
    }

    /// The parts taken out as the face goes leave the place the reader they gave, and a place
    /// told its reader as its row is made keeps it before any parts come. Turned red by a take
    /// that keeps no reader (`FaceSite::take`), or a reader told that the place does not keep
    /// (`FaceSite::know_reader`).
    #[cfg(any(unix, windows))]
    #[test]
    fn parts_taken_out_and_a_row_told_its_reader_leave_the_reader_in_the_place() {
        let told = alloc::sync::Arc::new(WakeTally(core::sync::atomic::AtomicU32::new(0)));
        let site = FaceSite::<crate::sync::Shared, ReadParts>::empty();
        assert!(site.hold(read_parts(&told)).is_none());
        assert!(site.take().is_some(), "the parts taken out");
        assert_eq!(wakes_of_a_tell_on_the_empty_place(&site, &told), 1);
        let made = FaceSite::<crate::sync::Shared, ReadParts>::empty();
        made.know_reader(Some(core::task::Waker::from(alloc::sync::Arc::clone(
            &told,
        ))));
        assert_eq!(wakes_of_a_tell_on_the_empty_place(&made, &told), 1);
    }

    /// A close made by the place's holder tells the place's facts what it left owed on the link, as
    /// a send does, since a close writes the link. Turned red by a close that tells nothing
    /// (`close_held`).
    #[cfg(wz_link_owes)]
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
                told: Ended::default(),
            }),
            Ended::default(),
        );
        assert!(site.hold(parts).is_none());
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
    #[cfg(wz_link_owes)]
    struct Sending {
        sending: Rc<Cell<bool>>,
    }

    #[cfg(wz_link_owes)]
    impl SessionDatagramLink for Sending {
        fn service(&self) {}

        fn next_unit(&self) -> Option<crate::session_drive::HeldUnit> {
            None
        }

        fn unit_over(
            &self,
            _unit: crate::session_drive::HeldUnit,
            _after: crate::session_drive::AfterUnit,
        ) -> bool {
            false
        }

        #[cfg(wz_link_owes)]
        fn owes_write(&self) -> bool {
            self.sending.get()
        }

        #[cfg(wz_link_owes)]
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
    #[cfg(wz_link_owes)]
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
                told: Ended::default(),
            }),
            Ended::default(),
        );
        assert!(site.hold(parts).is_none());
        let facts = site.facts();
        // The read's step, begun while a send holds the place and writes the link, tells as the
        // send writes, and the send lets go having written every byte.
        let read_through = |tell: &dyn Fn(WriteMark)| {
            let send = site.hold_send().expect("a free place is held");
            sending.set(true);
            tell(facts.write_mark());
            sending.set(false);
            drop(send);
        };
        read_through(&|mark: WriteMark| {
            facts.wrote(mark, link.owes_write());
        });
        assert!(
            facts.owes_write(),
            "CONTROL: a held half told as a write left owed outlives the send"
        );
        facts.wrote(facts.write_mark(), false);
        assert!(!facts.owes_write(), "CONTROL: a later drain clears it");
        read_through(&|mark: WriteMark| {
            facts.read_wrote(mark, &link);
        });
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

    /// A read whose step finds the link's send half held by a send under the place waits for that
    /// send, not for the link's room: what it tells names the link's input alone, though the place
    /// still owes the write the send may be making and the reader answers of its own, and the send
    /// wakes the reader as it lets go, once. A read that stopped names nothing of the link, whose
    /// input it would not read. CONTROL: a step that finds the half free tells what the link owes
    /// and leaves no tell. Turned red by a read that still looks to the room
    /// (`FaceSite::read_wrote` leaving `ReadFacts::waits_for_place` unset) or leaves no tell for
    /// the holder (`NEXT_TELL`): a wait for room ends at once on a link with room, and the read
    /// turns again without end; and by a wait that leaves the link's input out (`FaceEntry::of`),
    /// which holds back what the peer sends for as long as the send lasts.
    #[cfg(any(unix, windows))]
    #[cfg(wz_link_owes)]
    #[test]
    fn a_read_that_finds_the_send_half_held_waits_for_its_holder_not_for_room() {
        let sending = Rc::new(Cell::new(false));
        let (_owner, link) = owning(
            Sending {
                sending: Rc::clone(&sending),
            },
            (),
        );
        let site = FaceSite::<crate::sync::Shared, ReadParts>::empty();
        let told = alloc::sync::Arc::new(WakeTally(core::sync::atomic::AtomicU32::new(0)));
        let wakes = || told.0.load(Ordering::SeqCst);
        assert!(site.hold(read_parts(&told)).is_none());
        let facts = site.facts();
        let step_of = |owes: bool, stopped: bool| {
            let mut read = ReadFacts::default();
            site.read_wrote(facts.write_mark(), &link, &mut read);
            read.waits_for_room = owes;
            read.reads_stopped = stopped;
            facts.tell(read);
            look_of(facts, FaceSite::<crate::sync::Shared, ReadParts>::TELLS)
        };
        let step = || step_of(false, false);
        let entry = |look: WireLook| {
            FaceEntry::of(
                0,
                look,
                Some(WaitOn::Socket(3)),
                #[cfg(wz_link_steps)]
                None,
            )
        };
        facts.wrote(facts.write_mark(), true);
        assert_eq!(
            step(),
            WireLook::Quiet,
            "CONTROL: a free half tells it owes none"
        );
        assert_eq!(wakes(), 0, "CONTROL: a free half leaves no tell");
        facts.wrote(facts.write_mark(), true);
        let send = site.hold_send().expect("a free place is held");
        sending.set(true);
        assert_eq!(
            step(),
            WireLook::WaitsForPlace,
            "a read that met the send waits for its holder"
        );
        assert_eq!(
            entry(step_of(true, false)),
            entry(WireLook::Quiet),
            "on the link's input alone, whatever its reader owes"
        );
        assert_eq!(
            entry(step_of(true, true)),
            FaceEntry::Unnamed,
            "and on nothing of a link it reads no more of"
        );
        assert!(
            facts.owes_write(),
            "CONTROL: the write owed before the send stays owed"
        );
        assert_eq!(wakes(), 0, "nothing told while the send holds the place");
        sending.set(false);
        drop(send);
        assert_eq!(wakes(), 1, "the send woke the reader as it let go");
        assert_eq!(step(), WireLook::Quiet, "the next step finds the half free");
        assert_eq!(wakes(), 1, "a step that finds it free leaves no tell");
    }

    /// A write left owed while a drain is under way stays owed once the drain ends, and a drain
    /// begun after it clears it: the counts keep a write that a single flag would lose to the
    /// drain's clear. Turned red by a drain that sets the count it reads as it ends rather than
    /// as it began, or a write left owed that does not move its count.
    #[cfg(wz_link_owes)]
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
    #[cfg(wz_link_owes)]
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

    /// The crossing told for a link is read back as told, none before it is told and none once the
    /// place is cleared for its next link. Turned red by a code read as another value, or a
    /// crossing a cleared place keeps (`SiteFacts::clear`).
    #[cfg(all(feature = "listen", feature = "link-settings"))]
    #[test]
    fn the_crossing_told_for_a_link_is_read_back_until_its_place_is_cleared() {
        let facts = SiteFacts::new();
        assert_eq!(facts.crossing(), None, "nothing told");
        for crossing in [
            Some(CrossingLinks::TieByZid),
            Some(CrossingLinks::KeepEach),
            None,
        ] {
            facts.tell_crossing(crossing);
            assert_eq!(facts.crossing(), crossing);
        }
        facts.tell_crossing(Some(CrossingLinks::KeepEach));
        facts.clear();
        assert_eq!(facts.crossing(), None, "a cleared place states none");
    }

    /// The wait for room told for a link is read back, one past the fact's width as the longest it
    /// holds, and none before it is told or once the place is cleared for its next link. Turned
    /// red by a wait a cleared place keeps, or one cut to its low bits.
    #[cfg(feature = "link-times")]
    #[test]
    fn the_wait_for_room_told_for_a_link_is_read_back_until_its_place_is_cleared() {
        let facts = SiteFacts::new();
        assert_eq!(facts.send_wait_ms(), None, "nothing told");
        for (told, read) in [
            (Some(150), Some(150)),
            (Some(1 << 40), Some(u64::from(u32::MAX))),
            (None, None),
        ] {
            facts.tell_send_wait(told);
            assert_eq!(facts.send_wait_ms(), read);
        }
        facts.tell_send_wait(Some(150));
        facts.clear();
        assert_eq!(facts.send_wait_ms(), None, "a cleared place states none");
    }

    /// The window with no progress told for a link is read back, one past the fact's width as the
    /// longest it holds, and none before it is told or once the place is cleared. Turned red by a
    /// window a cleared place keeps, or one read off the send wait's fact.
    #[cfg(feature = "link-times")]
    #[test]
    fn the_window_told_for_a_link_is_read_back_until_its_place_is_cleared() {
        let facts = SiteFacts::new();
        assert_eq!(facts.no_progress_us(), None, "nothing told");
        for (told, read) in [
            (Some(900), Some(900)),
            (Some(1 << 40), Some(u64::from(u32::MAX))),
            (None, None),
        ] {
            facts.tell_no_progress(told);
            assert_eq!(facts.no_progress_us(), read);
        }
        facts.tell_no_progress(Some(900));
        assert_eq!(facts.send_wait_ms(), None, "apart from the send wait");
        facts.clear();
        assert_eq!(facts.no_progress_us(), None, "a cleared place states none");
    }

    /// A row's one look tells its entry by its count while the link is waited on for its input alone
    /// or gives no entry: each tell of what it waits on moves the count on. A link that holds input,
    /// waits for a buffer or for room or owes a write has its entry read, and one that holds input
    /// is held input only while the row names a wait. The walk that reads the entry tells its count
    /// where the look does. Turned red by a look or a walk that tells a count for a link its facts
    /// say more of, or a tell that leaves the count as it was.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn a_rows_look_tells_its_entry_while_its_input_alone_is_waited_on() {
        let facts = SiteFacts::new();
        let walked = |facts: &SiteFacts| {
            let entry = || {
                let on = Some(WaitOn::Socket(3));
                Some(FaceEntry::of(
                    0,
                    look_of(facts, true),
                    on,
                    #[cfg(wz_link_steps)]
                    None,
                ))
            };
            facts.read_counted(0, entry).told
        };
        let none = facts.look_row();
        assert!(!none.holds && !none.established);
        let none = none.told.expect("a row with no link names nothing");
        facts.tell_wait(Some(WaitOn::Socket(3)));
        facts.tell_untimed();
        facts.tell(ReadFacts {
            established: true,
            ..ReadFacts::default()
        });
        let placed = facts.look_row();
        assert!(placed.established && !placed.holds);
        let placed = placed.told.expect("its input alone is waited on");
        assert!(placed > none, "a tell moves the count on");
        for more in [
            ReadFacts {
                holds_input: true,
                ..ReadFacts::default()
            },
            ReadFacts {
                waits_for_buffer: true,
                ..ReadFacts::default()
            },
            ReadFacts {
                waits_for_room: true,
                ..ReadFacts::default()
            },
            ReadFacts {
                reads_stopped: true,
                ..ReadFacts::default()
            },
            ReadFacts {
                waits_for_place: true,
                ..ReadFacts::default()
            },
        ] {
            facts.tell(more);
            let look = facts.look_row();
            assert_eq!((look.told, look.holds), (None, more.holds_input));
            assert_eq!(facts.holds_unread(), more.holds_input, "{more:?}");
            assert_eq!(walked(&facts), None, "{more:?}");
        }
        facts.tell(ReadFacts::default());
        assert_eq!(walked(&facts), Some(placed));
        #[cfg(wz_link_owes)]
        {
            facts.wrote(facts.write_mark(), true);
            assert_eq!(facts.look_row().told, None, "a write owed: its room too");
            facts.wrote(facts.write_mark(), false);
        }
        assert_eq!(facts.look_row().told, Some(placed));
        facts.end_wait();
        facts.tell(ReadFacts {
            holds_input: true,
            ..ReadFacts::default()
        });
        assert!(!facts.look_row().holds, "nothing reads that input");
        assert!(!facts.holds_unread(), "nor does a walk of the dues");
        facts.tell(ReadFacts::default());
        assert!(facts.look_row().told.is_some_and(|told| told > placed));
    }

    /// A row's count only rises, over every link the row is given, one after another: what a read's
    /// wait is kept by (`FacesNamed`) sums the rows' counts, and a count set back would let the
    /// sum come to what it was with another link in the row. Turned red by a place cleared, a wait
    /// ended or a link placed that writes the count anew.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn a_rows_count_only_rises_over_the_links_it_is_given() {
        let facts = SiteFacts::new();
        let count = |facts: &SiteFacts| facts.look_row().told.expect("an entry its count tells");
        let mut last = count(&facts);
        for handle in [3, 4, 3] {
            facts.tell_wait(Some(WaitOn::Socket(handle)));
            facts.tell_untimed();
            let placed = count(&facts);
            assert!(placed > last, "the link of {handle} moves the count on");
            facts.end_wait();
            let ended = count(&facts);
            assert!(ended > placed, "so does its end");
            facts.clear();
            last = count(&facts);
            assert!(last >= ended, "a place cleared for its next link keeps it");
        }
    }

    /// Every word a read can tell reads back as it was told, a look finds the row at rest unless a
    /// fact owes it more than its input, and of all of them one row stands at rest: the one of
    /// `ReadFacts::STANDING`. Turned red by a fact left out of the word (`ReadFacts::word`) or out of
    /// what keeps a row from its rest (`READ_UNREST`), and by a rest told of a link that is not
    /// established or has a Close.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn a_row_that_stands_at_rest_is_one_a_look_finds_so() {
        let facts = SiteFacts::new();
        let mut stood = 0;
        for bits in 0..512u32 {
            for close_word in [0, 1, READ_CLOSE_MASK] {
                let set = |at: u8| bits & (1 << at) != 0;
                let told = ReadFacts {
                    established: set(0),
                    holds_input: set(1),
                    waits_for_buffer: set(2),
                    waits_for_room: set(3),
                    reads_stopped: set(4),
                    close_word,
                    peer_closed: set(5),
                    waits_for_place: set(6),
                    refused_answer: set(7),
                    answers_anew: set(8),
                };
                facts.tell(told);
                assert_eq!(facts.read(), told);
                let look = facts.look_row();
                assert_eq!(look.established, told.established, "{told:?}");
                let owes = set(1) || set(2) || set(3) || set(4) || set(6);
                assert_eq!(look.told.is_none(), owes, "{told:?}");
                let stands = facts.stands_at_rest();
                assert_eq!(stands, told == ReadFacts::STANDING, "{told:?}");
                assert!(
                    !stands || look.told.is_some(),
                    "{told:?}: as a look reads it"
                );
                stood += usize::from(stands);
            }
        }
        assert_eq!(stood, 1);
        facts.tell(ReadFacts::STANDING);
        #[cfg(wz_link_owes)]
        {
            let mark = facts.write_mark();
            let _ = facts.wrote(mark, true);
            assert!(!facts.stands_at_rest(), "a write is owed");
            let _ = facts.wrote(facts.write_mark(), false);
        }
        #[cfg(feature = "udp-listen")]
        {
            facts.hear_sorted();
            facts.tell_sorted();
            assert!(!facts.stands_at_rest(), "input was sorted for it");
            facts.take_sorted();
        }
        assert!(facts.stands_at_rest(), "and it rests again");
    }

    /// A link placed whose stack may keep a timer has its entry read and that timer asked for at
    /// every wait, and never rests; one that keeps none rests as in a build with no such stack, and is
    /// asked nothing. Each link the row is given is judged by what was told of it alone, over an end
    /// and a placing anew in either order, and a row with no link keeps none. Turned red by a timer
    /// told past its link's end (`SiteFacts::write_wait`), by a link untold taken for one that keeps
    /// none, or by a stack asked though it keeps none (`row_entry`).
    #[cfg(all(wz_link_steps, any(feature = "listen", feature = "group")))]
    #[test]
    fn a_row_asks_the_timer_of_the_link_that_keeps_one_and_of_no_other() {
        let site = FaceSite::<crate::sync::Confined<TestOwner>, ApartParts>::empty();
        let row = OnSite::new(&site, Rc::new(HeldEnd::default()));
        let facts = site.facts();
        let asked = core::cell::Cell::new(0);
        let reads = |timed: bool| {
            let before = asked.get();
            let read = read_row_by(&row, 0, || {
                asked.set(asked.get() + 1);
                Some(7)
            });
            assert_eq!(facts.keeps_timer(), timed);
            assert_eq!(asked.get() - before, usize::from(timed), "asked");
            assert_eq!(facts.look_row().told.is_none(), timed, "a look");
            assert_eq!(read.told.is_none(), timed, "a walk");
            assert_eq!(facts.stands_at_rest(), !timed, "a turn");
            read.entry.and_then(|entry| entry.stack_left_us())
        };
        facts.tell(ReadFacts::STANDING);
        assert_eq!(reads(false), None, "a row with no link");
        for timed in [true, false, false, true, true, false] {
            facts.tell_wait(Some(crate::session_drive::WaitOn::Socket(3)));
            if !timed {
                facts.tell_untimed();
            }
            assert_eq!(reads(timed), timed.then_some(7_000));
            facts.end_wait();
            assert_eq!(reads(false), None, "its link went");
        }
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
        link: Link<PlacedLink<SiteFaceRow>>,
        life: UnicastLink,
    }

    /// The row a [`SiteFace`]'s link is placed from, its place and its link's end: the engine's
    /// row, which outlives the records that keep a handle on it.
    #[cfg(any(unix, windows))]
    type SiteFaceRow = OnSite<'static, crate::sync::Shared>;

    /// A row of a [`SiteFace`] that lives as long as the test's records, its place holding
    /// `parts` and its link ended by `end`.
    #[cfg(any(unix, windows))]
    fn site_face_row(parts: Option<ApartParts>, end: &Rc<HeldEnd>) -> &'static SiteFaceRow {
        let site: &'static FaceSite<crate::sync::Shared, ApartParts> =
            Box::leak(Box::new(FaceSite::empty()));
        if let Some(parts) = parts {
            assert!(site.hold(parts).is_none(), "an empty place takes the parts");
        }
        Box::leak(Box::new(OnSite::new(site, Rc::clone(end))))
    }

    /// The link a [`SiteFace`]'s record keeps, placed from `row`.
    #[cfg(any(unix, windows))]
    fn placed_from(row: &'static SiteFaceRow) -> Link<PlacedLink<SiteFaceRow>> {
        // SAFETY: the row is never let go of, so it outlives every read of the link.
        Link::Placed(unsafe { PlacedLink::new(row, None, None) })
    }

    #[cfg(any(unix, windows))]
    #[cfg(any(unix, windows))]
    impl PeerParts for SiteFace {
        type Row = ();
        type Told = ();
        type Placed = PlacedLink<SiteFaceRow>;
        type Made = core::convert::Infallible;
        type Dial = Dial<Answer>;
        type Replay = ();
        type Facts = ();
        type Ingress = ();
        type Lost = ();
        type Slot = ();
        type Words = ();
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = ();
        type Common = ();
        type Life = wz_session_core::link_life::FaceLife;
        type Up = wz_session_core::face_table::FaceUp;
    }

    #[cfg(any(unix, windows))]
    impl PeerLink for SiteFace {
        type Pump = OwnedHeapLink;
        type MadeBy = OpenedLink<OwnedHeapLink>;

        fn hold_made(_: &mut PeerLocked<Self>, _: Self::MadeBy) {}
    }

    #[cfg(any(unix, windows))]
    impl Seed for SiteFace {
        fn seed(self) -> Seeded<Self> {
            Seeded {
                id: self.id,
                link: self.link,
                life: self.life,
                lost: (),
            }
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
        let wire = face.link.wire().expect("a link is placed");
        assert!(
            Rc::ptr_eq(&wire.end(), &first_end),
            "CONTROL: the first link reads its row"
        );
        faces.put_link(0, Link::Idle);
        let first_reads = first.reads.get();
        faces.put_link(0, placed_from(second));
        faces.end_faces(&mut ());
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

        faces.end_faces(&mut ());
        assert!(faces.faces().all(|face| face.link.placed().is_none()));
        assert_eq!(
            faces.message_reading().messages,
            11,
            "the links ended stay counted"
        );
    }

    /// What a test's link that counted `counted` reads as its totals: as many frames lost, twice
    /// as many messages, and as many bytes sent where its transport counters are kept.
    #[cfg(feature = "lifetime-counts")]
    fn counted_totals(counted: u64) -> LinkTotals {
        LinkTotals {
            lost_frames: counted,
            lost_messages: counted * 2,
            #[cfg(wz_link_stats)]
            stats: {
                let mut stats = wz_session_core::stats::TransportStatsReport::default();
                stats.tx.bytes = usize::try_from(counted).unwrap_or(usize::MAX);
                stats
            },
        }
    }

    /// `lifetime-counts` — a session's totals never fall: what each link counted stays once it
    /// is let go of (put over, its face dropped, the links ended), read no more after that, so
    /// a link that comes back starts a life of its own beside what the one before it counted.
    /// Turned red by totals of the links held alone (a retire left out of `put_link` or
    /// `drop_face`), by a link let go of still read, or by a retire at a drop that was refused.
    #[cfg(feature = "lifetime-counts")]
    #[test]
    fn the_link_totals_keep_what_the_links_let_go_of_had_counted() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let counting = |counted: u64| {
            let session = session(true, None);
            session.counted.set(counted);
            let counter = Rc::clone(&session.counted);
            (Link::Placed(wire(&local, session, false, false)), counter)
        };
        let mut faces = supervisor(Link::Idle, 2);
        assert_eq!(
            faces.link_totals(),
            LinkTotals::default(),
            "no link, nothing counted"
        );

        let (first, first_count) = counting(3);
        faces.put_link(0, first);
        assert_eq!(
            faces.link_totals(),
            counted_totals(3),
            "a link put in counts"
        );
        first_count.set(5);
        assert_eq!(faces.link_totals(), counted_totals(5), "read as it counts");

        let (again, again_count) = counting(0);
        faces.put_link(0, again);
        assert_eq!(
            faces.link_totals(),
            counted_totals(5),
            "the link put over stays counted, its successor's life starts at 0"
        );
        first_count.set(9);
        again_count.set(1);
        assert_eq!(
            faces.link_totals(),
            counted_totals(6),
            "the link let go of is read no more"
        );

        let (taken, _) = counting(4);
        let taken = TestFace {
            id: 1,
            link: taken,
            life: idle_life(),
        };
        assert!(faces.place_face(1, taken).is_ok());
        assert_eq!(faces.link_totals(), counted_totals(10));
        assert_eq!(faces.drop_face(&(), 1), Some(1));
        assert_eq!(
            faces.link_totals(),
            counted_totals(10),
            "a dropped face's link stays counted"
        );
        assert_eq!(
            faces.drop_face(&(), 0),
            None,
            "CONTROL: the dial role's face is never dropped"
        );
        assert_eq!(
            faces.link_totals(),
            counted_totals(10),
            "so its link is not retired beside being held"
        );

        faces.end_faces(&mut ());
        assert_eq!(
            faces.link_totals(),
            counted_totals(10),
            "the links ended stay counted"
        );
    }

    /// A [`TestFace`] that keeps what its links lost over their lives, as a session's record does.
    #[cfg(feature = "lifetime-counts")]
    struct LossFace {
        face: TestFace,
        /// What the face was handed of the links it let go of (`PeerLink::life_lost`).
        lost: u64,
    }

    #[cfg(feature = "lifetime-counts")]
    #[cfg(feature = "lifetime-counts")]
    impl PeerParts for LossFace {
        type Row = ();
        type Told = ();
        type Placed = TestWire;
        type Made = core::convert::Infallible;
        type Dial = Dial<Answer>;
        type Replay = ();
        type Facts = ();
        type Ingress = ();
        type Lost = u64;
        type Slot = ();
        type Words = ();
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = ();
        type Common = ();
        type Life = wz_session_core::link_life::FaceLife;
        type Up = wz_session_core::face_table::FaceUp;
    }

    #[cfg(feature = "lifetime-counts")]
    impl PeerLink for LossFace {
        type Pump = OwnedHeapLink;
        type MadeBy = OpenedLink<OwnedHeapLink>;

        fn hold_made(_: &mut PeerLocked<Self>, _: Self::MadeBy) {}

        fn life_lost(row: &mut PeerLocked<Self>, loss: LinkLoss) {
            row.lost += loss.messages_this_life;
        }
    }

    #[cfg(feature = "lifetime-counts")]
    impl Seed for LossFace {
        fn seed(self) -> Seeded<Self> {
            Seeded {
                id: self.face.id,
                link: self.face.link,
                life: self.face.life,
                lost: self.lost,
            }
        }
    }

    /// `lifetime-counts` — a face is handed what each link it lets go of lost in its life, as the
    /// link is put over by the next one or by none, so it counts over the lives of its links
    /// while each link counts its own from zero; a face whose place holds no link is handed
    /// nothing, and a link is handed once. The CONTROL is the first link put in over no link.
    /// Turned red by a `put_link` that lets a link go without handing its loss to the face
    /// (`LinkSupervisor::link_in`), or by a link handed again once let go of.
    #[cfg(feature = "lifetime-counts")]
    #[test]
    fn a_face_is_handed_what_each_link_it_lets_go_of_lost() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let counting = |counted: u64| {
            let session = session(true, None);
            session.counted.set(counted);
            let counter = Rc::clone(&session.counted);
            (Link::Placed(wire(&local, session, false, false)), counter)
        };
        let dial = LossFace {
            face: TestFace {
                id: 100,
                link: Link::Idle,
                life: idle_life(),
            },
            lost: 0,
        };
        let mut faces: Supervised<Net, LossFace> =
            Supervised::new(Net, dial, 1, 2).expect("the heap holds two waits");
        let lost =
            |faces: &Supervised<Net, LossFace>| faces.face(0).expect("the dial role's face").lost;

        let (first, first_count) = counting(3);
        faces.put_link(0, first);
        assert_eq!(lost(&faces), 0, "CONTROL: a link put over no link");
        first_count.set(5);
        let (again, again_count) = counting(0);
        faces.put_link(0, again);
        assert_eq!(
            lost(&faces),
            10,
            "the first link's life, as it was let go of"
        );
        first_count.set(9);
        again_count.set(1);
        faces.put_link(0, Link::Idle);
        assert_eq!(
            lost(&faces),
            12,
            "the next link's life, and the first's no more"
        );
        faces.put_link(0, Link::Idle);
        assert_eq!(lost(&faces), 12, "no link let go of, nothing handed");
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
        let _ = faces.read_face(&(), 0, 100);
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
        faces.end_faces(&mut ());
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
    /// the dial names one apart (with `listen`), and a refusal names that same endpoint. A dial of
    /// the session's own is made for the node a lookup found, and one named apart for the node it
    /// names alone. Turned red by a named endpoint read as the life's row, by the node dropped on
    /// the way, or by a lookup's node read for an endpoint named apart.
    #[test]
    fn a_dials_endpoint_is_its_lifes_row_unless_it_names_one_apart() {
        let texts = texts_of(NAMED);
        let found = [0xF0; 16];
        let listed = dialing(None);
        let reached = listed.reaches(0, &texts);
        assert_eq!(reached.text, NAMED);
        #[cfg(any(feature = "link-settings", feature = "key-wire-forms"))]
        assert_eq!(reached.at, EndpointAt::Dial(0));
        assert_eq!(listed.name().refused_at(2), EndpointAt::Dial(2));
        assert_eq!(listed.name().dialled_for(Some(found)), Some(found));
        assert_eq!(listed.name().dialled_for(None), None);
        #[cfg(feature = "listen")]
        {
            let text = LocatorText::try_from("tcp/1.2.3.4:1").expect("a row");
            let node = [0xA1; 16];
            for (named, made_for) in [
                (DialNamed::apart(text.clone()), None),
                (DialNamed::for_node(text.clone(), node), Some(node)),
            ] {
                let dial = Dial::named(named, Begun::alone(Answer(None, None)));
                let reached = dial.reaches(0, &texts);
                assert_eq!(reached.text, "tcp/1.2.3.4:1");
                #[cfg(any(feature = "link-settings", feature = "key-wire-forms"))]
                assert_eq!(
                    reached.at,
                    EndpointAt::Named,
                    "what a row states is not the endpoint's named apart"
                );
                assert_eq!(dial.name().refused_at(2), EndpointAt::Named);
                assert_eq!(dial.name().dialled_for(Some(found)), made_for);
            }
        }
    }

    /// A dial that made its link leaves what it names of its endpoint in its face's row, where the
    /// link's handshake reads it, and no dial under way; a link put in the face takes it with it.
    /// So does the link made as the dial began (`LinkSupervisor::put_begun`). Turned red by a name
    /// let go of with the stack's dial, or by one left for the face's next dial.
    #[cfg(feature = "listen")]
    #[test]
    fn a_made_link_leaves_its_dials_name_in_the_row_until_a_link_is_put() {
        let gone = Rc::new(Cell::new(0));
        let mut faces = keeping_at_once(&gone);
        let named = |begun| {
            let text = LocatorText::try_from("tcp/1.2.3.4:1").expect("a row");
            Dial::named(DialNamed::apart(text), begun)
        };
        let answer = Answer(Some(Ok(made_at_once(&gone))), None);
        faces.put_dial(0, named(Begun::alone(answer)));
        assert_eq!(faces.read_face(&(), 0, 0).input, LinkInput::DialMade);
        let holds_name = |faces: &Supervised<AtOnce, Keeping>| {
            let face = faces.face(0).expect("the dial role's face");
            let name = face.dial.as_ref().map(|dial| dial.name().refused_at(0));
            assert!(faces.face_dial(0).is_none(), "no dial is under way");
            (matches!(face.link, Link::Made(_)), name)
        };
        assert_eq!(holds_name(&faces), (true, Some(EndpointAt::Named)));
        faces.put_link(0, Link::Idle);
        assert_eq!(holds_name(&faces), (false, None));

        let made = Some(made_at_once(&gone));
        let begun = named(Begun::default());
        faces.links.put_begun(&mut faces.table, 0, begun, made);
        assert_eq!(holds_name(&faces), (true, Some(EndpointAt::Named)));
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
    /// and its refusal kept in the face's place; a handshake's establishment before its end; an established
    /// link's end; and nothing for a face whose link moved, or one past the table. Turned red by a
    /// read that keeps an answered dial in the face, or reads an ended handshake that completed
    /// as ended.
    #[test]
    fn a_face_is_read_as_the_input_its_life_takes() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let mut faces = supervisor(Link::Idle, 2);
        faces.put_dial(0, dialing(Some(Err(LinkOpenError::Refused))));
        let read = faces.read_face(&(), 0, 0);
        assert_eq!(read.input, LinkInput::DialRefused);
        assert_eq!(
            faces.refusal(0),
            Some(TransportRefusal::unreachable(
                EndpointAt::Dial(0),
                Refusal::Link(LinkOpenError::Refused)
            )),
            "the refusal is kept in the face's place, named by the endpoint dialled"
        );
        assert!(
            matches!(dial(&faces).link, Link::Idle),
            "the dial is let go of"
        );
        assert!(faces.face_dial(0).is_none(), "and its row with it");
        let again = faces.read_face(&(), 0, 0);
        assert_eq!(again.input, LinkInput::Tick, "answered once");
        // A dial whose link the memory had no room for ends the retry of the open that dialled
        // it; one refused for a stack out of sockets leaves it (the CONTROL).
        use wz_session_core::link_life::OpenRetry as Retry;
        for (refused, goes_on) in [
            (LinkOpenError::Exhausted, true),
            (LinkOpenError::NoMemory, false),
        ] {
            let face = faces.face_mut(0).expect("the dial role's face");
            face.life = FaceLife::from(life_as(LinkRole::Dial, Retry::Endless, &[LinkInput::Open]));
            let left = face.life.open_left();
            faces.put_dial(0, dialing(Some(Err(refused))));
            assert_eq!(faces.read_face(&(), 0, 0).input, LinkInput::DialRefused);
            assert_eq!(
                faces.refusal(0),
                Some(TransportRefusal::unreachable(
                    EndpointAt::Dial(0),
                    Refusal::Link(refused)
                ))
            );
            let face = faces.face_mut(0).expect("the dial role's face");
            assert_eq!(face.life.open_left() == left, goes_on, "{refused:?}");
        }
        faces.face_mut(0).expect("the dial role's face").life = FaceLife::from(idle_life());

        // The dial role's life is walked to its handshake, as the session's carrying out does.
        let face = faces.face_mut(0).expect("the dial role's face");
        let _ = face.test_life().input(LinkInput::Open, 0);
        let _ = face.test_life().input(LinkInput::DialMade, 0);
        let _ = face.test_life().input(LinkInput::HandshakeBegun, 0);
        faces.put_link(
            0,
            Link::Placed(wire(&local, session(true, None), false, true)),
        );
        let read = faces.read_face(&(), 0, 0);
        assert_eq!(read.input, LinkInput::Established, "before its end");

        let face = faces.face_mut(0).expect("the dial role's face");
        let _ = face.test_life().input(LinkInput::Established, 0);
        assert_eq!(face.life.phase(), LinkPhase::Up);
        let read = faces.read_face(&(), 0, 0);
        assert_eq!(
            read.input,
            LinkInput::Ended,
            "an established link that ended"
        );
        faces.put_link(
            0,
            Link::Placed(wire(&local, session(true, None), false, false)),
        );
        let read = faces.read_face(&(), 0, 0);
        assert_eq!(read.input, LinkInput::Tick);

        let past = faces.read_face(&(), 9, 0);
        assert_eq!(past.input, LinkInput::Tick, "past the table");
    }

    /// A link that reads nothing and counts the times it is let go of.
    struct Handed(Rc<Cell<u32>>);

    impl SessionDatagramLink for Handed {
        fn service(&self) {}

        fn next_unit(&self) -> Option<crate::session_drive::HeldUnit> {
            None
        }

        fn unit_over(
            &self,
            _unit: crate::session_drive::HeldUnit,
            _after: crate::session_drive::AfterUnit,
        ) -> bool {
            false
        }
    }

    impl wz_session_core::link::BoxedLinkDriver for Handed {
        fn send_blocking(
            &self,
            _bytes: &[u8],
            _reliability: wz_session_core::reliability::Reliability,
        ) -> wz_session_core::link::LinkSendOutcome {
            wz_session_core::link::LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    impl Drop for Handed {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// A link made as its dial began, counting in `gone` the times it is let go of.
    fn made_at_once(gone: &Rc<Cell<u32>>) -> OpenedLink<OwnedHeapLink> {
        HeapBody::made(&Default::default(), |place| {
            HeapBody::write(place, Handed(gone.clone()))
        })
        .expect("the heap has room")
    }

    /// A network that makes the link of every dial as it begins, each counting in `.0` the times
    /// it is let go of.
    struct AtOnce(Rc<Cell<u32>>);

    impl SessionLinks for AtOnce {
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = crate::session_drive::NoListener<HeapBody>;
        type Waits = crate::session_drive::NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            place: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            HeapBody::write(place, Handed(self.0.clone()))
        }
    }

    /// A test face that keeps the link its dial made in its link, as a session's record keeps it
    /// for its handshake.
    struct Keeping {
        face: TestFace,
        link: Link<TestWire, OpenedLink<OwnedHeapLink>>,
    }

    impl PeerParts for Keeping {
        type Row = ();
        type Told = ();
        type Placed = TestWire;
        type Made = OpenedLink<OwnedHeapLink>;
        type Dial = Dial<Answer>;
        type Replay = ();
        type Facts = ();
        type Ingress = ();
        type Lost = ();
        type Slot = ();
        type Words = ();
        type Site = ();
        type Session = ();
        type Body = ();
        type Group = ();
        type Common = ();
        type Life = wz_session_core::link_life::FaceLife;
        type Up = wz_session_core::face_table::FaceUp;
    }

    impl PeerLink for Keeping {
        type Pump = OwnedHeapLink;
        type MadeBy = OpenedLink<OwnedHeapLink>;

        fn hold_made(row: &mut PeerLocked<Self>, made: Self::MadeBy) {
            row.link = Link::Made(made);
        }
    }

    impl Seed for Keeping {
        fn seed(self) -> Seeded<Self> {
            Seeded {
                id: self.face.id,
                link: self.link,
                life: self.face.life,
                lost: (),
            }
        }
    }

    /// The dial role's face of a table of two that keeps what its dial made, its life dialing.
    /// Its network makes each link as its dial begins, counting in `gone` the times one is let go of.
    fn keeping_at_once(gone: &Rc<Cell<u32>>) -> Supervised<AtOnce, Keeping> {
        let face = TestFace {
            id: 100,
            link: Link::Idle,
            life: life_in(&[LinkInput::Open]),
        };
        let mut faces = Supervised::new(
            AtOnce(gone.clone()),
            Keeping {
                face,
                link: Link::Idle,
            },
            2,
            2,
        )
        .expect("the heap holds two waits");
        faces.texts = texts_of("tcp/127.0.0.1:7447");
        faces
    }

    /// A link the stack made as its dial began is held by its face in place of the dial it held.
    /// The dial role's face reads it made at once, as the dial that asked it; a face given it
    /// (`LinkSupervisor::put_begun`) reads the dial under way, and made at its next read, which
    /// the look that carries out the life's handshake makes; a link made for a face past the table
    /// is let go of. Turned red by a link made at once left in the dial's row or a face that keeps
    /// the dial it held (`LinkSupervisor::dial`), by a face given one that reads it made
    /// before its read (`LinkSupervisor::put_begun`), or by a read that does not answer the held
    /// link made (`LinkSupervisor::read_face`).
    #[test]
    fn a_link_made_as_its_dial_begins_is_held_by_its_face_and_read_made() {
        let gone = Rc::new(Cell::new(0));
        let mut faces = keeping_at_once(&gone);
        faces.put_dial(0, dialing(None));
        assert!(faces.face_dial(0).is_some(), "a dial under way");
        assert_eq!(
            faces.dial(0),
            LinkInput::DialMade,
            "the dial role's dial is made"
        );
        assert!(
            faces.face_dial(0).is_none(),
            "the dial it held is let go of"
        );
        let face = faces.face(0).expect("the dial role's face");
        assert!(
            matches!(face.link, Link::Made(_)),
            "the face's link holds the link it was handed"
        );
        assert_eq!(gone.get(), 0);

        let unbegun = || Dial::named(DialNamed::default(), Begun::default());
        let mut faces = keeping_at_once(&gone);
        let mut dial = unbegun();
        let over = DialOver::default();
        let made = faces
            .links
            .begin_dial(&mut dial, over, &faces.texts, &mut InCell);
        let Ok(made) = made else {
            panic!("the network makes every link");
        };
        assert!(made.is_some(), "made in the call");
        assert!(dial.begun.pending.is_none(), "and no dial left under way");
        let input = faces.links.put_begun(&mut faces.table, 0, dial, made);
        assert_eq!(
            input,
            LinkInput::DialPending,
            "made at the face's next read"
        );
        assert!(faces
            .face(0)
            .is_some_and(|face| matches!(face.link, Link::Made(_))));
        assert_eq!(faces.read_face(&(), 0, 0).input, LinkInput::DialMade);

        let under_way = dialing(None);
        let input = faces.links.put_begun(&mut faces.table, 1, under_way, None);
        assert_eq!(input, LinkInput::DialPending);

        let lost = Rc::new(Cell::new(0));
        let made = Some(made_at_once(&lost));
        let input = faces.links.put_begun(&mut faces.table, 9, unbegun(), made);
        assert_eq!(input, LinkInput::DialPending, "past the table");
        assert_eq!(lost.get(), 1, "the link made for no face is let go of");
        assert_eq!(
            faces.dial(9),
            LinkInput::DialPending,
            "a dial for no face is not begun"
        );
    }

    /// A face's endpoint is dialled in its row in one call, begun and asked once there: a host's
    /// address begun and refused at that ask passes to the next, left under way in the row and
    /// asked nothing until the face's next read; one the network begins no address of, and one no dial reads, is refused in the call, the
    /// refusal kept in the face's place under the endpoint its life dials and the row let go of.
    /// Turned red by a dial not asked as it begins, a refusal at the begin that is not kept or
    /// leaves the dial in the row, or one that ends in another refusal (`Dial::step_on`), or by an
    /// address passed to asked in the same call.
    #[test]
    fn a_faces_endpoint_is_begun_and_asked_once_in_its_row() {
        use wz_session_core::transport_refusal::DialRefused;

        let (v6, v4) = loopbacks();
        let dialled = |hosts: Hosts, endpoint: &str| {
            let face = TestFace {
                id: 100,
                link: Link::Idle,
                life: life_in(&[LinkInput::Open]),
            };
            let mut faces: Supervised<Hosts, TestFace> =
                Supervised::new(hosts, face, 1, 2).expect("the heap holds two waits");
            faces.texts = texts_of(endpoint);
            let input = faces.dial(0);
            (faces, input)
        };

        let hosts = Hosts::new(&[(v6, Says::Refused), (v4, Says::UnderWay)]);
        let (faces, input) = dialled(hosts, NAMED);
        assert_eq!(input, LinkInput::DialPending);
        assert_eq!(*faces.links.links().dialled.borrow(), vec![v6, v4]);
        assert!(faces.face_dial(0).is_some(), "under way in the face's row");
        assert!(faces
            .face(0)
            .is_some_and(|face| matches!(face.link, Link::Dialing)));

        let hosts = Hosts::new(&[(v6, Says::Refused), (v4, Says::Refused)]);
        let (mut faces, input) = dialled(hosts, NAMED);
        assert_eq!(input, LinkInput::DialPending, "the second is not asked");
        assert_eq!(*faces.links.links().dialled.borrow(), vec![v6, v4]);
        assert_eq!(faces.read_face(&(), 0, 0).input, LinkInput::DialRefused);

        let nowhere = Refusal::Link(LinkOpenError::Unsupported);
        let unread = Refusal::Locator(DialRefused::BadAddress);
        for (says, endpoint, why) in [
            (Says::RefusedAtOnce, NAMED, nowhere),
            (Says::UnderWay, "tcp/no-port", unread),
        ] {
            let (faces, input) = dialled(Hosts::new(&[(v4, says)]), endpoint);
            assert_eq!(input, LinkInput::DialRefused, "{endpoint}");
            assert_eq!(
                faces.refusal(0),
                Some(TransportRefusal::unreachable(EndpointAt::Dial(0), why)),
                "{endpoint}"
            );
            assert!(faces.face_dial(0).is_none(), "{endpoint}: no dial is left");
            assert!(faces
                .face(0)
                .is_some_and(|face| matches!(face.link, Link::Idle)));
        }
    }

    /// A link made for a face and never placed is let go of with the link put in its place, and
    /// at the session's end, which tells its peer nothing. Turned red by a made link kept beside
    /// the link that replaced it (`LinkSupervisor::put_link`) or past the end
    /// (`LinkSupervisor::tell_end`).
    #[test]
    fn a_made_link_goes_with_the_link_put_in_its_place_and_with_the_end() {
        let gone = Rc::new(Cell::new(0));
        let mut faces = keeping_at_once(&gone);
        assert_eq!(faces.dial(0), LinkInput::DialMade);
        faces.put_link(0, Link::Idle);
        assert_eq!(gone.get(), 1, "let go of with the link put in its place");

        let mut faces = keeping_at_once(&gone);
        assert_eq!(faces.dial(0), LinkInput::DialMade);
        assert_eq!(gone.get(), 1, "held until the end");
        faces.links.tell_end(&mut faces.table);
        assert_eq!(gone.get(), 2, "let go of at the end");
        assert!(faces
            .face(0)
            .is_some_and(|face| matches!(face.link, Link::Idle)));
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
        let read = faces.read_face(&(), 0, 0);
        assert_eq!(read.input, LinkInput::DepartureTold);
        set_life(&mut faces, backing_off());
        let read = faces.read_face(&(), 0, 0);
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
        assert_eq!(faces.read_face(&(), 0, 0).role, LinkRole::Dial);
        #[cfg(feature = "listen")]
        {
            assert_eq!(faces.read_face(&(), 1, 0).role, LinkRole::Taken);
            assert_eq!(faces.read_face(&(), 9, 0).role, LinkRole::Taken);
        }
        // Without `listen` no face is taken besides the dial: a place past the first is read in the
        // one role there is.
        #[cfg(not(feature = "listen"))]
        {
            assert_eq!(faces.read_face(&(), 1, 0).role, LinkRole::Dial);
            assert_eq!(faces.read_face(&(), 9, 0).role, LinkRole::Dial);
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
        assert_eq!(faces.read_face(&(), 0, 0).role, LinkRole::Dial);
        assert_eq!(faces.read_face(&(), 1, 0).role, LinkRole::Dial);
        #[cfg(feature = "listen")]
        assert_eq!(faces.read_face(&(), 0, 0).input, LinkInput::Tick);
    }

    /// A dial that is over is let go of and hands over the endpoint it dialled, the session's own
    /// in the row its life dialled it to, or, with `listen`, the one it names apart; the face waits from then. A face that held no dial waits all the same and
    /// hands none, and a face past the table is left as it is.
    #[test]
    fn an_ended_dial_hands_over_its_endpoint_and_its_face_waits() {
        let mut faces = supervisor(Link::Idle, 2);
        faces.put_dial(0, dialing(None));
        assert_eq!(faces.end_dial(0, 3), Some(EndpointAt::Dial(3)));
        assert!(matches!(dial(&faces).link, Link::Idle));
        assert!(faces.face_dial(0).is_none(), "the row is let go of");

        #[cfg(feature = "listen")]
        {
            let text = LocatorText::try_from("tcp/1.2.3.4:1").expect("a row");
            let named = Dial::named(DialNamed::apart(text), Begun::alone(Answer(None, None)));
            faces.put_dial(0, named);
            assert_eq!(
                faces.end_dial(0, 3),
                Some(EndpointAt::Named),
                "a name apart, not the row"
            );
        }

        faces.put_link(0, Link::Idle);
        assert_eq!(faces.end_dial(0, 0), None, "no dial, no endpoint");
        assert!(matches!(dial(&faces).link, Link::Idle));

        assert_eq!(faces.end_dial(5, 0), None, "past the table");
        assert!(matches!(dial(&faces).link, Link::Idle));
    }

    /// A dial is put in its face and asked there once: one under way stays there and reads as under
    /// way, and one answered at once is let go of and placed, its refusal kept in the face's
    /// place, the dial it took the place of let go of. Turned red by an answered dial left in the
    /// face, one under way not put there, or a refusal at once not kept (`ask_dial` not asking the
    /// dial through `LinkSupervisor::step_dial`).
    #[test]
    fn a_dial_under_way_is_put_in_its_face_and_one_answered_at_once_is_placed() {
        let (asks, answered_asks) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let mut faces = supervisor(Link::Idle, 1);
        let answered = faces.ask_dial(0, Begun::alone(Answer(None, Some(asks.clone()))));
        assert_eq!(answered, LinkInput::DialPending, "the dial is under way");
        assert_eq!(asks.get(), 1, "asked once");
        assert!(matches!(dial(&faces).link, Link::Dialing));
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
        assert_eq!(answered, LinkInput::DialRefused);
        assert_eq!(
            faces.refusal(0),
            Some(TransportRefusal::unreachable(
                EndpointAt::Dial(0),
                Refusal::Link(LinkOpenError::Refused)
            )),
            "the refusal is kept in the face's place"
        );
        assert_eq!(answered_asks.get(), 1, "asked once");
        assert_eq!(
            Rc::strong_count(&answered_asks),
            1,
            "an answered dial is not left in the face"
        );
        assert!(faces.face_dial(0).is_none(), "the face holds no dial");
        assert_eq!(
            Rc::strong_count(&asks),
            1,
            "the dial the answered one took the place of is let go of"
        );
    }

    /// A dial under way is asked where it lies in its face: unanswered, it stays there; answered,
    /// it is let go of, the face holds no link, and its refusal is kept in the face's place, named
    /// by the endpoint it dialled. A face that holds no dial and one past the table answer
    /// nothing, and nothing is asked of them. Turned red by an answered dial left in its face, by
    /// one taken out of it while the network has not answered, or a refusal named by another
    /// endpoint than the one its face's life dials (`LinkSupervisor::read_face`).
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
        let life = faces.face_mut(0).expect("the dial role's face").test_life();
        life.input(LinkInput::Open, 0);
        life.input(LinkInput::DialRefused, 0);
        let refused = Answer(Some(Err(LinkOpenError::Refused)), Some(asks.clone()));
        faces.put_dial(0, Dial::new(refused));
        assert_eq!(
            faces.answer_face_dial(&(), 0),
            Some(LinkInput::DialRefused),
            "the network answered"
        );
        assert_eq!(
            faces.refusal(0),
            Some(TransportRefusal::unreachable(
                EndpointAt::Dial(1),
                Refusal::Link(LinkOpenError::Refused)
            )),
            "named by the endpoint its face's life dials"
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
    /// its place's row (`clear`), or a link put over a dial that leaves the dial there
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

    /// A node whose zid is a higher number than `[7, 1]`, the node these tests reach.
    #[cfg(feature = "listen")]
    fn above_the_node() -> SessionZid {
        SessionZid::new(&[9, 9]).expect("a zid")
    }

    /// A node whose zid is a lower number than `[7, 1]`.
    #[cfg(feature = "listen")]
    fn below_the_node() -> SessionZid {
        SessionZid::new(&[3]).expect("a zid")
    }

    /// A session not yet told its own node keeps, of two links that crossed, the one it dialled:
    /// its node, none, is below every zid by number. Turned red by a judgement whose untold node
    /// ranks above a node.
    #[cfg(feature = "listen")]
    #[test]
    fn an_untold_node_keeps_the_link_it_dialled() {
        let at = SessionZid::new(&[7, 1]).expect("a zid");
        for node in [above_the_node(), below_the_node(), at] {
            let judged = |held, new| {
                judge_second_link_by(LinkTieOrder::ZidNumber, held, new, &[], node.as_slice())
            };
            assert_eq!(judged(false, true), SecondLink::Replace);
            assert_eq!(judged(true, false), SecondLink::Refuse);
        }
    }

    /// Under the `link-admission` policy off and `crossing-links` `tie-by-zid`, two nodes that
    /// dial each other at once keep, at each end, the link the lower zid dialled, judged once both links are up: the link that comes up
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
            let told = (dial.told.clone(), taken.told.clone());
            let mut faces = supervisor(Link::Placed(wire(&local, dial, false, true)), 2);
            faces.links.tie_links_by(local_zid, order);
            faces.links.admit_links(false);
            faces.links.cross_links_by(CrossingLinks::TieByZid);
            let taken = TestFace {
                life: idle_life(),
                id: 1,
                link: Link::Placed(wire(&local, taken, false, true)),
            };
            assert!(faces.place_face(1, taken).is_ok());
            (faces, told)
        };
        // The face at `at` reads its link established, and its life is brought up with it.
        let comes_up = |faces: &mut Supervised<Net>, at: usize| {
            let id = if at == 0 { 100 } else { 1 };
            let read =
                faces.read_dial_node(&(), at, id, handshaking, LinkInput::Established, false);
            if read == LinkInput::Established {
                faces.face_mut(at).expect("the face").life = FaceLife::from(up_life());
            }
            read
        };

        for (local_zid, dial_kept) in [(below_the_node(), true), (above_the_node(), false)] {
            // The dial role's link up first.
            let (mut faces, (dial_told, taken_told)) = pair(local_zid);
            assert_eq!(
                (comes_up(&mut faces, 0), dial_told.get(), taken_told.get()),
                (LinkInput::Established, 0, 0),
                "dial kept {dial_kept}, dial role first: kept, nothing ended yet"
            );
            assert_eq!(
                (comes_up(&mut faces, 1), dial_told.get(), taken_told.get()),
                if dial_kept {
                    (LinkInput::HeldElsewhere, 0, 0)
                } else {
                    (LinkInput::Established, 1, 0)
                },
                "dial kept {dial_kept}, then the taken face: judged by the zids"
            );

            // The taken face's link up first, the dial role's still in its handshake.
            let (mut faces, (dial_told, taken_told)) = pair(local_zid);
            assert_eq!(
                (comes_up(&mut faces, 1), dial_told.get(), taken_told.get()),
                (LinkInput::Established, 0, 0),
                "dial kept {dial_kept}, taken face first: kept, nothing ended yet"
            );
            assert_eq!(
                (comes_up(&mut faces, 0), dial_told.get(), taken_told.get()),
                if dial_kept {
                    (LinkInput::Established, 0, 1)
                } else {
                    (LinkInput::HeldElsewhere, 0, 0)
                },
                "dial kept {dial_kept}, then the dial role: judged by the zids"
            );
        }
    }

    /// A link told its end in place of another holds its node no more: once the link kept in its
    /// place is lost, the dial role stands by for nothing while the told one is read on, and the
    /// link its next dial brings up is judged against none, so the told link is told nothing again.
    /// The CONTROL is the link before it was told, which holds the node. Turned red by a told link
    /// found among those that reach the node (`LinkSupervisor::link_to_node`).
    #[cfg(feature = "listen")]
    #[test]
    fn a_link_told_its_end_holds_its_node_no_more() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        let dial = || dialled(session(false, Some(&node)));
        let taken = session(true, Some(&node));
        let told = taken.told.clone();
        let mut faces = supervisor(Link::Placed(wire(&local, dial(), false, true)), 2);
        let order = SessionPolicy::defaults().link_tie_order();
        faces.links.tie_links_by(below_the_node(), order);
        faces.links.admit_links(false);
        faces.links.cross_links_by(CrossingLinks::TieByZid);
        let taken = TestFace {
            life: up_life(),
            id: 1,
            link: Link::Placed(wire(&local, taken, false, true)),
        };
        assert!(faces.place_face(1, taken).is_ok());
        assert!(faces.node_is_held(&(), &node, 100), "CONTROL: not told yet");

        let comes_up = |faces: &mut Supervised<Net>| {
            faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Established, false)
        };
        assert_eq!(comes_up(&mut faces), LinkInput::Established);
        assert_eq!(
            told.get(),
            1,
            "CONTROL: the dial role's link is the one kept"
        );
        assert!(!faces.node_is_held(&(), &node, 100));
        assert_eq!(faces.held_node(&(), 0, 100), None);

        faces.put_link(0, Link::Placed(wire(&local, dial(), false, true)));
        assert_eq!(comes_up(&mut faces), LinkInput::Established);
        assert_eq!(told.get(), 1, "a told link is no rival");
    }

    /// A crossing stated for a link is read in place of the session's, and two links to one node
    /// are judged against each other only where each is judged by its node: under the session's
    /// `tie-by-zid` a link that states `keep-each`, dialled or taken, comes up beside the other
    /// one up and is kept, where the CONTROL, stating none, is refused by the zids; under the
    /// session's `keep-each` two links that both state `tie-by-zid` are judged, and one that
    /// states it beside one that states nothing is not. Turned red by a rule that reads the
    /// session's crossing alone (`LinkSupervisor::read_node`), or a rival found among links that
    /// keep each (`LinkSupervisor::link_to_node`).
    #[cfg(all(feature = "listen", feature = "link-settings"))]
    #[test]
    fn a_crossing_stated_for_a_link_is_read_in_place_of_the_sessions() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let order = SessionPolicy::defaults().link_tie_order();
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        // The dial role's link and a taken face's, both to `node`, stating `dial` and `taken` of
        // their crossing under the session's `crossing`, the session's zid the lower, so the
        // zids keep the dial role's: the dial role's comes up first, and what the taken face's
        // read comes to as it comes up beside it.
        let second_up =
            |crossing: CrossingLinks, dial: Option<CrossingLinks>, taken: Option<CrossingLinks>| {
                let dial = Session {
                    crossing: dial,
                    ..dialled(session(false, Some(&node)))
                };
                let taken = Session {
                    crossing: taken,
                    ..session(false, Some(&node))
                };
                let mut faces = supervisor(Link::Placed(wire(&local, dial, false, true)), 2);
                faces.links.tie_links_by(below_the_node(), order);
                faces.links.admit_links(false);
                faces.links.cross_links_by(crossing);
                let taken = TestFace {
                    life: idle_life(),
                    id: 1,
                    link: Link::Placed(wire(&local, taken, false, true)),
                };
                assert!(faces.place_face(1, taken).is_ok());
                let first =
                    faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Established, false);
                assert_eq!(first, LinkInput::Established, "the first link up is kept");
                faces.face_mut(0).expect("the dial role's face").life = FaceLife::from(up_life());
                faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false)
            };
        let (tie, keep) = (CrossingLinks::TieByZid, CrossingLinks::KeepEach);

        assert_eq!(
            second_up(tie, None, None),
            LinkInput::HeldElsewhere,
            "CONTROL: stating nothing, the zids refuse the taken face's link"
        );
        assert_eq!(
            second_up(tie, Some(keep), None),
            LinkInput::Established,
            "the dial role's link keeps each: no rival of the taken face's"
        );
        assert_eq!(
            second_up(tie, None, Some(keep)),
            LinkInput::Established,
            "the taken face's link keeps each: judged against none"
        );
        if <CrossingLinks as PolicyValue>::DOMAIN.contains(keep) {
            assert_eq!(
                second_up(keep, Some(tie), Some(tie)),
                LinkInput::HeldElsewhere,
                "both state the zids' rule: judged by the zids"
            );
            assert_eq!(
                second_up(keep, Some(tie), None),
                LinkInput::Established,
                "the dial role's states the zids' rule, the taken face's the session's keep-each"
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
        let (dial_told, taken_told) = (dial.told.clone(), taken.told.clone());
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
            (dial_told.get(), taken_told.get()),
            (0, 0),
            "neither link's peer is told an end"
        );
        faces.face_mut(1).expect("the taken face").life = FaceLife::from(up_life());
        let cut = faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Ended, true);
        assert_eq!(cut, LinkInput::HeldElsewhere, "the cut handshake stands by");
        let face = faces.face_mut(0).expect("the dial role's face");
        assert!(face.test_life().input(cut, 0).end_handshake().is_some());
        assert_eq!(face.life.phase(), LinkPhase::Held);
        faces.put_link(0, Link::Idle);
        assert_eq!(
            faces.read_dial_node(&(), 0, 100, LinkPhase::Held, LinkInput::Tick, false),
            LinkInput::Tick,
            "the dial role dials nothing while the link up holds the node"
        );
        assert_eq!(taken_told.get(), 0, "the link up is never told an end");
    }

    /// Under `keep-each`, with the `link-admission` policy off, no link is judged by its node,
    /// but the dial role dials for a session with the node: its handshake cut at a node a taken
    /// face holds stands by for it, dials nothing while that face holds it and is told the node is
    /// free once none does, whatever way the cut came, read off the face or by its owner. A taken
    /// face's handshake cut there is read by the node too, and the face goes with its link as at an
    /// end of it. CONTROL: with no other face the cut is read as it came. Turned red by a
    /// `keep-each` read that hands every input back as it came (`LinkSupervisor::read_node`),
    /// which dials the node again as often as it cuts the dial, for as long as the session with it
    /// stands.
    #[cfg(feature = "listen")]
    #[test]
    fn under_keep_each_the_dial_role_cut_at_a_held_node_stands_by_for_it() {
        let keep = CrossingLinks::KeepEach;
        if !<CrossingLinks as PolicyValue>::DOMAIN.contains(keep) {
            return;
        }
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        let mut faces = supervisor(
            Link::Placed(wire(
                &local,
                dialled(session(false, Some(&node))),
                false,
                true,
            )),
            2,
        );
        faces.links.admit_links(false);
        faces.links.cross_links_by(keep);
        assert_eq!(
            faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Ended, true),
            LinkInput::Ended,
            "CONTROL: no other face holds the node"
        );
        let taken = TestFace {
            life: up_life(),
            id: 1,
            link: Link::Placed(wire(&local, session(true, Some(&node)), false, true)),
        };
        assert!(faces.place_face(1, taken).is_ok());
        assert_eq!(
            faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Ended, true),
            LinkInput::HeldElsewhere,
            "a taken face's cut handshake is read by the node too"
        );
        let gone = life_as(
            LinkRole::Taken,
            wz_session_core::link_life::OpenRetry::Once,
            &[LinkInput::Taken],
        )
        .input(LinkInput::HeldElsewhere, 0);
        assert!(
            gone.removes() && gone.dial().is_none(),
            "and the taken face goes with its link, dialling nothing"
        );
        assert_eq!(
            faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Ended, true),
            LinkInput::HeldElsewhere,
            "the dial role's cut handshake stands by for the node"
        );
        set_life(
            &mut faces,
            life_in(&[
                LinkInput::Open,
                LinkInput::DialMade,
                LinkInput::HandshakeBegun,
            ]),
        );
        let read = faces.read_face(&(), 0, 0);
        assert_eq!(
            read.input,
            LinkInput::HeldElsewhere,
            "read off the face alike"
        );
        let face = faces.face_mut(0).expect("the dial role's face");
        let held = face.test_life().input(read.input, 0);
        assert!(held.end_handshake().is_some() && held.dial().is_none());
        assert_eq!(face.life.phase(), LinkPhase::Held);
        faces.put_link(0, Link::Idle);
        assert_eq!(
            faces.read_face(&(), 0, 0).input,
            LinkInput::Tick,
            "the dial role dials nothing while the taken face holds the node"
        );
        assert!(faces.drop_face(&(), 1).is_some());
        assert_eq!(
            faces.read_face(&(), 0, 0).input,
            LinkInput::NodeFree,
            "the dial role dials the node again once no face holds it"
        );
    }

    /// The dial role's link up that ends while a taken face holds its node stands by for the node,
    /// under either crossing rule, with the `link-admission` policy off: the session with the node
    /// stands, so the dial role dials nothing while that face holds the node, and is told it free
    /// once none does, a node a link reached. The same question about the node serves a handshake
    /// cut there and a link up that ended. A taken face's link up that ends beside it is read as
    /// it came. CONTROL: with no other face the end is read as it came, a loss dialled again.
    /// Turned red by a reading that stands the dial role by only for a handshake cut
    /// (`LinkSupervisor::read_node`), which reads a link up that a node cut for the one it keeps
    /// as lost and dials the node again at once, as often as it cuts.
    #[cfg(feature = "listen")]
    #[test]
    fn the_dial_roles_link_up_cut_at_a_held_node_stands_by_for_it() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        for crossing in [CrossingLinks::TieByZid, CrossingLinks::KeepEach] {
            if !<CrossingLinks as PolicyValue>::DOMAIN.contains(crossing) {
                continue;
            }
            let mut faces = supervisor(
                Link::Placed(wire(
                    &local,
                    dialled(session(true, Some(&node))),
                    false,
                    true,
                )),
                2,
            );
            faces
                .links
                .tie_links_by(below_the_node(), SessionPolicy::defaults().link_tie_order());
            faces.links.admit_links(false);
            faces.links.cross_links_by(crossing);
            assert_eq!(
                faces.read_dial_node(&(), 0, 100, LinkPhase::Up, LinkInput::Ended, false),
                LinkInput::Ended,
                "CONTROL, {crossing:?}: no other face holds the node"
            );
            let taken = TestFace {
                life: up_life(),
                id: 1,
                link: Link::Placed(wire(&local, session(true, Some(&node)), false, true)),
            };
            assert!(faces.place_face(1, taken).is_ok());
            assert_eq!(
                faces.read_dial_node(&(), 1, 1, LinkPhase::Up, LinkInput::Ended, false),
                LinkInput::Ended,
                "{crossing:?}: a taken face's link up ends as it came"
            );
            assert_eq!(
                faces.read_dial_node(&(), 0, 100, LinkPhase::Up, LinkInput::Ended, false),
                LinkInput::HeldElsewhere,
                "{crossing:?}: the dial role's link up cut at a held node stands by"
            );
            faces.put_link(0, Link::Idle);
            assert_eq!(
                faces.read_dial_node(&(), 0, 100, LinkPhase::Held, LinkInput::Tick, false),
                LinkInput::Tick,
                "{crossing:?}: nothing is dialled while the taken face holds the node"
            );
            assert!(faces.drop_face(&(), 1).is_some());
            assert_eq!(
                faces.read_dial_node(&(), 0, 100, LinkPhase::Held, LinkInput::Tick, false),
                LinkInput::NodeFree,
                "{crossing:?}: a node its own link reached is free once no face holds it"
            );
        }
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

    /// The handshake of a link is judged for a life that awaits it alone, and changes nothing of
    /// the life or of the links by itself: a link to a node no other face holds comes up, and
    /// asked again before the life was told it reads the same. A face at rest, one that is up and
    /// a place that holds none read as nothing come. Turned red by a judging of a life in another
    /// phase (`LinkSupervisor::read_handshake`), which would bring a link up twice.
    #[cfg(feature = "listen")]
    #[test]
    fn a_completing_handshake_is_judged_for_a_life_that_awaits_it() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let handshaking = life_in(&[
            LinkInput::Open,
            LinkInput::DialMade,
            LinkInput::HandshakeBegun,
        ]);
        let first = dialled(session(false, Some(&[7u8, 1])));
        let mut faces = supervisor(Link::Placed(wire(&local, first, false, true)), 2);
        let read = |faces: &mut Supervised<Net>, at| {
            let Supervised { links, table, .. } = faces;
            links.read_handshake(&*table, at)
        };
        assert_eq!(read(&mut faces, 0), LinkInput::Tick, "at rest");
        set_life(&mut faces, handshaking);
        assert_eq!(read(&mut faces, 0), LinkInput::Established);
        assert_eq!(read(&mut faces, 0), LinkInput::Established, "nothing moved");
        set_life(&mut faces, up_life());
        assert_eq!(read(&mut faces, 0), LinkInput::Tick, "up");
        assert_eq!(read(&mut faces, 1), LinkInput::Tick, "a place with no face");
    }

    /// With the link admission, a link that comes up at a node the session holds a link up to is
    /// refused, whichever way each went and whichever zid is lower, and the link up is kept, its
    /// peer told no end: the admission's books settled the two while both were in their
    /// handshakes. A dial role refused so stands by while the link up holds the node, and dials
    /// nothing. The CONTROL is the session told it admits nothing (its `link-admission` policy
    /// off) and ties two crossing links by zid (`tie-by-zid`), where the two, both up, are judged
    /// by the zids: the session's zid the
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
            let told = (dial.told.clone(), taken.told.clone());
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
            (faces, told)
        };

        for (local_zid, lower) in [
            (below_the_node(), "this session's"),
            (above_the_node(), "the node's"),
        ] {
            // The node dialled first and its link is up: the dial role's comes up beside it.
            let (mut faces, (dial_told, taken_told)) = pair(local_zid, false, true);
            assert_eq!(
                faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Established, false),
                LinkInput::HeldElsewhere,
                "the lower zid {lower}: the dial role's link is refused"
            );
            assert_eq!(
                (dial_told.get(), taken_told.get()),
                (0, 0),
                "the lower zid {lower}: the link up is kept, no peer told an end"
            );
            assert_ne!(
                faces.read_dial_node(&(), 0, 100, LinkPhase::Held, LinkInput::Tick, false),
                LinkInput::NodeFree,
                "the lower zid {lower}: the dial role stands by while the link up holds the node"
            );

            // The session dialled first and its link is up: the taken face's comes up beside it.
            let (mut faces, (dial_told, taken_told)) = pair(local_zid, true, false);
            assert_eq!(
                faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false),
                LinkInput::HeldElsewhere,
                "the lower zid {lower}: the taken face's link is refused"
            );
            assert_eq!(
                (dial_told.get(), taken_told.get()),
                (0, 0),
                "the lower zid {lower}: the dial role's link up is kept, no peer told an end"
            );
        }

        let (mut faces, (dial_told, taken_told)) = pair(below_the_node(), false, true);
        faces.links.admit_links(false);
        faces.links.cross_links_by(CrossingLinks::TieByZid);
        assert_eq!(
            faces.read_dial_node(&(), 0, 100, handshaking, LinkInput::Established, false),
            LinkInput::Established,
            "CONTROL: under the policy off, both up, the link the lower zid dialled is kept"
        );
        assert_eq!(
            (dial_told.get(), taken_told.get()),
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
            let told = (dial.told.clone(), taken.told.clone());
            let mut faces = supervisor(Link::Placed(wire(&local, dial, false, true)), 2);
            faces.links.tie_links_by(local_zid, order);
            let taken = TestFace {
                life: idle_life(),
                id: 1,
                link: Link::Placed(wire(&local, taken, false, true)),
            };
            assert!(faces.place_face(1, taken).is_ok());
            (faces, told)
        };
        let taken_up = |faces: &mut Supervised<Net>| {
            faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false)
        };

        for (local_zid, lower) in [
            (below_the_node(), "this session's"),
            (above_the_node(), "the node's"),
        ] {
            let (mut faces, (dial_told, taken_told)) = pair(local_zid, false);
            assert_eq!(
                taken_up(&mut faces),
                LinkInput::Established,
                "the lower zid {lower}: the taken face's link is kept"
            );
            assert_eq!(
                (dial_told.get(), taken_told.get()),
                (0, 0),
                "the lower zid {lower}: no peer is told its link ends"
            );
        }
        let (mut faces, (dial_told, taken_told)) = pair(above_the_node(), true);
        assert_eq!(
            taken_up(&mut faces),
            LinkInput::Established,
            "CONTROL: the link the lower zid dialled is kept"
        );
        assert_eq!(
            (dial_told.get(), taken_told.get()),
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
            let first_told = first.told.clone();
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
                    first_told.get()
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
    /// The CONTROL is a crossing link, which the rule ends in both builds and under both values
    /// where the session's `crossing-links` is `tie-by-zid`, as told here.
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
            let told = first.told.clone();
            let mut faces = supervisor(Link::Placed(wire(&local, first, false, true)), 2);
            faces
                .links
                .tie_links_by(below_the_node(), SessionPolicy::defaults().link_tie_order());
            if let Some(admits) = admits {
                faces.links.admit_links(admits);
            }
            faces.links.cross_links_by(CrossingLinks::TieByZid);
            let face = TestFace {
                life: idle_life(),
                id: 1,
                link: Link::Placed(wire(&local, second, false, true)),
            };
            assert!(faces.place_face(1, face).is_ok());
            (faces, told)
        };
        let up = |faces: &mut Supervised<Net>| {
            faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false)
        };

        let (mut faces, first_told) = pair(dialled(session(false, Some(&node))), None);
        #[cfg(not(feature = "link-admission"))]
        assert_eq!(
            (up(&mut faces), first_told.get()),
            (LinkInput::Established, 0),
            "without the admission the second link is a face of its own"
        );
        #[cfg(feature = "link-admission")]
        assert_eq!(
            (up(&mut faces), first_told.get()),
            (LinkInput::HeldElsewhere, 0),
            "with the admission the link up first is kept"
        );
        let (mut faces, first_told) = pair(dialled(session(false, Some(&node))), Some(true));
        assert_eq!(
            (up(&mut faces), first_told.get()),
            if cfg!(feature = "link-admission") {
                (LinkInput::HeldElsewhere, 0)
            } else {
                (LinkInput::Established, 0)
            },
            "told the session admits its links, the build's admission decides"
        );
        let (mut faces, first_told) = pair(dialled(session(false, Some(&node))), Some(false));
        assert_eq!(
            (up(&mut faces), first_told.get()),
            (LinkInput::Established, 0),
            "under the policy off the second link is a face of its own"
        );

        // CONTROL: the second link went the other way, so the two crossed, and comes up beside
        // the first, up; the session's zid is the lower, so the link it dialled, the first, is
        // kept and the second refused.
        for admits in [None, Some(true), Some(false)] {
            let (mut faces, first_told) = pair(session(false, Some(&node)), admits);
            set_life(&mut faces, up_life());
            assert_eq!(
                (up(&mut faces), first_told.get()),
                (LinkInput::HeldElsewhere, 0),
                "a crossing link is judged in every build, admitting {admits:?}"
            );
        }
    }

    /// Under `link-takeover` `package`, a link taken off a port that comes up at a node an
    /// established link taken off a port holds ends that link's session at once where the package
    /// answers so, telling its peer nothing, and is kept, with the admission told on or off; and so
    /// for a link this session dialled where the package takes every link's place. Under
    /// `keep-held`, as told nothing, the two are judged as before, here a face each, the held link
    /// neither told nor ended. No link the package leaves is ended: one this session dialled, or
    /// one still in its handshake, under a package that takes taken and established links alone,
    /// the CONTROLS. Turned red by a `read_node` that reads no takeover
    /// (`LinkSupervisor::take_over`), one that hands the package the held link other than as it
    /// is, or one that tells a retired link's peer a Close.
    #[cfg(feature = "link-takeover")]
    #[test]
    fn a_link_taken_off_a_port_takes_over_the_one_its_node_held_under_link_takeover() {
        use wz_session_core::link_admission::HeldLink;
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let node = [7u8, 1];
        let handshaking = LinkPhase::Handshaking {
            row: 0,
            deadline_us: 0,
        };
        // A held link `first` to `node` at the dial role's place, its session a task that ends
        // only when it is ended, and a link taken off a port to the same node at a taken place, in
        // its handshake, the session's policies as told.
        /// What retire-held was: a link taken off a port and established is taken over.
        fn retire_held(held: HeldLink) -> bool {
            !held.dialled() && held.established()
        }
        let retire: TakesOver = retire_held;
        let every: TakesOver = |_| true;
        let pair = |first: Session, takes_over: Option<TakesOver>, admits: bool| {
            let ended = first.ended.clone();
            let running = local.spawn_local(core::future::pending::<DriverOutcome>());
            let held = wire_over(first, running, Quiet { holds: false });
            let mut faces = supervisor(Link::Placed(held), 2);
            faces
                .links
                .tie_links_by(below_the_node(), SessionPolicy::defaults().link_tie_order());
            faces.links.cross_links_by(CrossingLinks::KeepEach);
            faces.links.admit_links(admits);
            faces.links.take_over_links(takes_over);
            let face = TestFace {
                life: idle_life(),
                id: 1,
                link: Link::Placed(wire(&local, session(false, Some(&node)), false, true)),
            };
            assert!(faces.place_face(1, face).is_ok());
            (faces, ended)
        };
        // The new link's input, how often the held link was told it ends, and whether its
        // session was ended.
        let up = |faces: &mut Supervised<Net>, held_told: &Rc<Cell<u32>>| {
            let input = faces.read_dial_node(&(), 1, 1, handshaking, LinkInput::Established, false);
            let held = dial(faces).link.wire().expect("the held link stays placed");
            (input, held_told.get(), held.finished())
        };

        for admits in [false, true] {
            let (mut faces, held_told) = pair(session(true, Some(&node)), Some(retire), admits);
            assert_eq!(
                up(&mut faces, &held_told),
                (LinkInput::Established, 0, true),
                "admitting {admits}: the held link goes untold and the new one is kept"
            );
        }
        let (mut faces, held_told) = pair(session(true, Some(&node)), None, false);
        assert_eq!(
            up(&mut faces, &held_told),
            (LinkInput::Established, 0, false),
            "keep-held: each link a face of its own, the held one told nothing"
        );
        let (mut faces, held_told) = pair(dialled(session(true, Some(&node))), Some(every), false);
        assert_eq!(
            up(&mut faces, &held_told),
            (LinkInput::Established, 0, true),
            "a link this session dialled goes where the package takes its place"
        );
        let retire = Some(retire);
        let (mut faces, held_told) = pair(dialled(session(true, Some(&node))), retire, false);
        assert_eq!(
            up(&mut faces, &held_told),
            (LinkInput::Established, 0, false),
            "CONTROL: a link this session dialled is not taken over"
        );
        let (mut faces, held_told) = pair(session(false, Some(&node)), retire, false);
        assert_eq!(
            up(&mut faces, &held_told),
            (LinkInput::Established, 0, false),
            "CONTROL: a link still in its handshake is not taken over"
        );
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
            faces.read_face(&(), 0, 0).input,
            LinkInput::Ended,
            "CONTROL: no other face holds the node"
        );
        let other = TestFace {
            life: idle_life(),
            id: 1,
            link: Link::Placed(wire(&local, session(true, Some(&node)), false, false)),
        };
        assert!(faces.place_face(1, other).is_ok());
        let read = faces.read_face(&(), 0, 0);
        assert_eq!(read.input, LinkInput::HeldElsewhere);
        let face = faces.face_mut(0).expect("the dial role's face");
        assert!(face
            .test_life()
            .input(read.input, 0)
            .end_handshake()
            .is_some());
        assert_eq!(face.life.phase(), LinkPhase::Held);
        faces.put_link(0, Link::Idle);
        assert_eq!(
            faces.read_face(&(), 0, 0).input,
            LinkInput::Tick,
            "the other face holds the node still"
        );
        assert!(faces.drop_face(&(), 1).is_some());
        assert_eq!(faces.read_face(&(), 0, 0).input, LinkInput::NodeFree);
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
    /// reads it so too, and neither the session's `link-admission` policy nor its `crossing-links`
    /// changes any of it, `keep-each` judging no link up by its node but this cut all the same.
    /// CONTROL: the same cut at a node no face holds is an end, after which the face's retry dials
    /// its endpoint again. Turned red by a reading that judges only the dial role's handshake over
    /// at a held node (`LinkSupervisor::read_node`), under `keep-each` or at all, which
    /// reads the cut as an end and leaves the added face dialling a node that cuts it for as long
    /// as its retry lasts.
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

        for (crossing, admits) in [CrossingLinks::TieByZid, CrossingLinks::KeepEach]
            .into_iter()
            .filter(|crossing| <CrossingLinks as PolicyValue>::DOMAIN.contains(*crossing))
            .flat_map(|crossing| [None, Some(true), Some(false)].map(|admits| (crossing, admits)))
        {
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
            faces.links.cross_links_by(crossing);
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
            let read = faces.read_face(&(), 2, 0);
            assert_eq!(
                read.input,
                LinkInput::Ended,
                "CONTROL, {crossing:?}, admitting {admits:?}: no face holds the node"
            );
            let again = faces
                .face_mut(2)
                .expect("the added face")
                .test_life()
                .input(read.input, 0);
            assert!(
                again.backs_off() && !again.removes(),
                "CONTROL, {crossing:?}, admitting {admits:?}: its retry dials the endpoint again"
            );
            assert!(faces.drop_face(&(), 2).is_some());

            assert!(faces.place_face(2, added(&node)).is_ok());
            let read = faces.read_face(&(), 2, 0);
            assert_eq!(
                read.input,
                LinkInput::HeldElsewhere,
                "{crossing:?}, admitting {admits:?}: a cut at a node another face holds"
            );
            let gone = faces
                .face_mut(2)
                .expect("the added face")
                .test_life()
                .input(read.input, 0);
            assert!(
                gone.removes(),
                "{crossing:?}, admitting {admits:?}: the face goes with its link"
            );
            assert!(
                !gone.backs_off() && gone.dial().is_none(),
                "{crossing:?}, admitting {admits:?}: and dials the node no further"
            );
            for input in [LinkInput::Ended, LinkInput::Tick] {
                assert_eq!(
                    faces.read_dial_node(&(), 2, 2, handshaking, input, true),
                    LinkInput::HeldElsewhere,
                    "{crossing:?}, admitting {admits:?}: an owner's own read of {input:?}"
                );
            }
            assert_eq!(
                faces.read_dial_node(&(), 0, 100, LinkPhase::Held, LinkInput::Tick, false),
                LinkInput::NodeFree,
                "{crossing:?}, admitting {admits:?}: the dial role stands by for no node an added face read"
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

            let read = faces.read_face(&(), 0, 0);
            assert_eq!(
                read.input,
                LinkInput::HeldElsewhere,
                "admitting {admits:?}: cut beside a link in its handshake"
            );
            let face = faces.face_mut(0).expect("the dial role's face");
            let held = face.test_life().input(read.input, 0);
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
                .test_life()
                .input(LinkInput::Established, 0);
            assert_eq!(
                faces.read_face(&(), 0, 0).input,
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
        let read = faces.read_face(&(), 0, 0);
        assert_eq!(
            read.input,
            LinkInput::HeldElsewhere,
            "admitting {admits:?}: cut beside a link in its handshake"
        );
        let face = faces.face_mut(0).expect("the dial role's face");
        let _ = face.test_life().input(read.input, 0);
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
            let read = faces.read_face(&(), 0, NOW_US);
            let face = faces.face_mut(0).expect("the dial role's face");
            let answered = face.test_life().input(read.input, NOW_US);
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

    /// A handshake that ended names the answer this end refused or that none came, else the Close
    /// this end staged over how its session's record says it ended, else how that record says it,
    /// unanswered where it says nothing, its task's end read as nothing of it, and leaves its face
    /// holding no link. Turned red by a refused answer or a deadline's end read as its Close's
    /// reason, another loss read over the Close this end staged, a loss read as another, a task's
    /// end read as a loss of its own, or a link left in its face.
    #[test]
    fn a_handshake_end_names_the_close_the_task_end_or_the_deadline() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let opening = |session| Link::Placed(wire(&local, session, false, false));
        let ended = |session| Link::Placed(wire(&local, session, false, true));
        let closed = Session {
            closed: Some(CloseReason::Generic),
            ..session(false, None)
        };
        let mut faces = supervisor(opening(closed), 1);
        assert_eq!(
            faces.end_handshake(0, Some(HandshakeLoss::ClosedByPeer)),
            HandshakeEnd::Closed(CloseReason::Generic),
            "this end's Close first"
        );
        faces.put_link(
            0,
            opening(Session {
                closed: Some(CloseReason::Generic),
                ..session(false, None)
            }),
        );
        assert_eq!(
            faces.end_handshake(0, None),
            HandshakeEnd::Closed(CloseReason::Generic),
            "a Close of a session told no end"
        );
        for refused in [
            HandshakeLoss::SizesRefused,
            HandshakeLoss::MessageRefused,
            HandshakeLoss::PatchRefused,
            HandshakeLoss::OpenAckLost,
            HandshakeLoss::SessionHeld,
            HandshakeLoss::Unanswered,
        ] {
            let closed = Session {
                closed: Some(CloseReason::Invalid),
                ..session(false, None)
            };
            faces.put_link(0, opening(closed));
            assert_eq!(
                faces.end_handshake(0, Some(refused)),
                HandshakeEnd::Ended(refused),
                "what this end refused, or waited out, over the reason its Close carries"
            );
        }
        for loss in [
            HandshakeLoss::LinkLost,
            HandshakeLoss::ClosedByPeer,
            HandshakeLoss::Unanswered,
        ] {
            faces.put_link(0, opening(session(false, None)));
            assert_eq!(
                faces.end_handshake(0, Some(loss)),
                HandshakeEnd::Ended(loss)
            );
            faces.put_link(0, ended(session(false, None)));
            assert_eq!(
                faces.end_handshake(0, Some(loss)),
                HandshakeEnd::Ended(loss),
                "a task that ended says nothing of how"
            );
        }
        faces.put_link(0, opening(session(false, None)));
        assert_eq!(
            faces.end_handshake(0, None),
            HandshakeEnd::Ended(HandshakeLoss::Unanswered),
            "given up with nothing told"
        );
        assert_eq!(
            faces.end_handshake(0, None),
            HandshakeEnd::Ended(HandshakeLoss::LinkLost),
            "the face holds no link once its handshake ended"
        );
        assert_eq!(
            faces.end_handshake(9, Some(HandshakeLoss::Unanswered)),
            HandshakeEnd::Ended(HandshakeLoss::LinkLost),
            "past the table"
        );
    }

    /// The node a face that stands by holds in these tests.
    fn held_node() -> SessionZid {
        SessionZid::new(&[7, 1]).expect("a zid")
    }

    /// The dial role's face, at the first place.
    fn dial(faces: &Supervised<Net>) -> &PeerLocked<TestFace> {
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
        let mut each = Vec::new();
        FacePlaces::each_placed(&faces.table, |at, face| each.push((at, face.id)));
        assert_eq!(each, placed, "the walk read whole");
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

    /// The rows of `rows` ports lent in a test's own memory, as a session's open lends them.
    #[cfg(feature = "listen")]
    fn lent_ports<T>(rows: usize) -> ListenRows<T> {
        use core::ptr::NonNull;

        let bytes = ListenRows::<T>::lent_bytes(rows).expect("within the address space");
        let memory = vec![0_u128; bytes.div_ceil(size_of::<u128>())].leak();
        // SAFETY: the memory is leaked, so it outlives the arena and every row it lends; it is
        // aligned as an arena's spans start, zero, at least `bytes` long, and used by nothing
        // else.
        let arena = unsafe { Arena::over_zeroed(NonNull::from(memory).cast::<u8>(), bytes) };
        // SAFETY: the one table asked lies at the arena's start, inside its bytes.
        let laid = unsafe { Laid::over(&arena, bytes) };
        ListenRows::placed(&laid, At::START, rows)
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

    /// An endpoint reads as the row its dial or its port names; a row past the last reads empty.
    #[test]
    fn an_endpoint_reads_from_its_row() {
        let texts = texts(&["udp/10.0.0.1:7447"], &["tcp/0.0.0.0:7447"]);
        assert_eq!(texts.dial_text(0), "udp/10.0.0.1:7447");
        assert_eq!(texts.dial_text(1), "", "past the dial rows");
        assert_eq!(texts.listen_text(0), "tcp/0.0.0.0:7447");
        assert_eq!(texts.listen_text(1), "", "past the listen rows");
    }

    /// A build that takes no port and dials no face beside the dial role's names an endpoint by
    /// its row alone. Turned red by a text left in that build's dial.
    #[cfg(not(feature = "listen"))]
    #[test]
    fn a_dial_of_a_build_that_only_dials_holds_nothing_of_its_endpoint() {
        assert_eq!(core::mem::size_of::<DialNamed>(), 0);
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
        assert_eq!(faces.idle_wait(&(), 10_000, [], None), Some(10_000));
        assert_eq!(faces.room, [LinkWait::port(WaitOn::Socket(7), 0, false)]);
        faces.waited(0);
        assert_eq!(faces.idle_wait(&(), 10_000, [], None), Some(1_000));
        assert!(faces.room.is_empty(), "a sleep");
    }

    /// A read's sleep ends at its bound to the microsecond: a bound of 3,500 µs, read off a face's
    /// row due 3,500 µs ahead, is slept for 3,500 µs, neither short of it (a sleep that ends early
    /// only to sleep again) nor past it. Turned red by a bound rounded to whole milliseconds on its
    /// way to the wait.
    #[test]
    fn a_reads_sleep_ends_at_its_bound_to_the_microsecond() {
        let mut faces = supervisor(Link::Idle, 1);
        set_life(&mut faces, backing_off());
        let wait = faces.idle_wait(&(), 3_500, [], None);
        assert_eq!(wait, Some(3_500), "the sleep is the 3,500 µs of its bound");
        assert!(faces.room.is_empty(), "a sleep");
    }

    /// A read reads no face's life for its bound: a face waiting to dial again, or with a dial
    /// under way, is slept on for the bound the read is handed, which the caller read off the
    /// face's row, where the look that answered the face armed its next look. A link holding input
    /// makes no wait. CONTROL: the face backs off until 5,000 µs, sooner than the bound. Turned red
    /// by a wait that bounds itself by a face's `UnicastLink::wake_at` again, the time the row
    /// already holds.
    #[test]
    fn a_read_sleeps_its_bound_whatever_its_faces_lives_and_does_not_wait_on_held_input() {
        let mut faces = supervisor(Link::Idle, 1);
        set_life(&mut faces, backing_off());
        assert_eq!(
            faces.face(0).map(|face| face.life.phase()),
            Some(LinkPhase::Backoff { until_us: 5_000 }),
            "CONTROL: backing off"
        );
        assert_eq!(
            faces.idle_wait(&(), 10_000, [], None),
            Some(10_000),
            "a face waiting to dial again sleeps the bound"
        );
        assert!(faces.room.is_empty(), "a sleep");
        faces.put_dial(0, dialing(None));
        set_life(
            &mut faces,
            life_in(&[LinkInput::Open, LinkInput::DialPending]),
        );
        assert_eq!(
            faces.idle_wait(&(), 10_000, [], None),
            Some(10_000),
            "a dial under way sleeps the bound"
        );
        assert!(faces.room.is_empty(), "a sleep");
        #[cfg(feature = "listen")]
        {
            faces.put_link(0, Link::Idle);
            set_life(&mut faces, standing_by());
            assert_eq!(
                faces.idle_wait(&(), 10_000, [], None),
                Some(10_000),
                "a face standing by sleeps the bound"
            );
            assert!(faces.room.is_empty(), "a sleep");
        }

        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        faces.put_link(
            0,
            Link::Placed(wire(&local, session(true, None), true, false)),
        );
        assert!(faces.holds_input());
        assert_eq!(
            faces.idle_wait(&(), 10_000, [], None),
            None,
            "a link that holds input"
        );
    }

    /// A face whose row is lent to a step on another thread is passed over by a read's wait and by
    /// its look at held input: its input and what its link holds are that step's. What is waited on
    /// beside the links (a group's input) is waited on still. CONTROL: the same face, not lent, is
    /// waited on, and its held input makes no wait. Turned red by a wait that reads a lent row
    /// (`RowsLent::holds` unread in `LinkSupervisor::put_session_waits` or the faces' entries).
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
            faces.wait_with(LentRows::of(rows), 10, [group], None)
        };
        assert!(wait_with(&mut faces, &none).is_some());
        assert_eq!(
            faces.room,
            [LinkWait::input(WaitOn::Socket(3)).of_face(0), group],
            "CONTROL: the face not lent is waited on"
        );
        faces.waited(0);
        assert!(wait_with(&mut faces, &lent).is_some());
        assert_eq!(faces.room, [group], "a lent face gives the wait no entry");
        faces.waited(0);
        faces.put_link(
            0,
            Link::Placed(wire(&local, session(true, None), true, false)),
        );
        assert_eq!(
            wait_with(&mut faces, &none),
            None,
            "CONTROL: held input makes no wait"
        );
        faces.waited(0);
        assert!(wait_with(&mut faces, &lent).is_some());
        assert_eq!(faces.room, [group], "a lent face's held input ends no wait");
        faces.waited(0);
    }

    /// A read waits on each link's handle, for its input, and for its room as well while it owes
    /// its stack a write, which no link of a build that writes each frame in its call does; what is
    /// waited on beside the links (a group's input) follows them.
    /// Turned red by a link that owes and is waited on for its input alone, or one that does not
    /// owe and wakes its owner on room.
    #[test]
    fn a_read_waits_on_each_links_handle_and_on_its_room_while_it_owes() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let group = LinkWait::input(WaitOn::Socket(9));
        for (owes, first) in [
            (false, LinkWait::input(WaitOn::Socket(3)).of_face(0)),
            (
                true,
                if cfg!(wz_link_owes) {
                    LinkWait::input_or_room(WaitOn::Socket(3)).of_face(0)
                } else {
                    LinkWait::input(WaitOn::Socket(3)).of_face(0)
                },
            ),
        ] {
            let mut faces = supervisor(
                Link::Placed(waited_wire(&local, WaitOn::Socket(3), owes)),
                1,
            );
            assert_eq!(faces.idle_wait(&(), 10_000, [group], None), Some(10_000));
            assert_eq!(faces.room, [first, group], "owes {owes}");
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
            (false, false, LinkWait::input(on).of_face(0)),
            (true, false, LinkWait::input_or_room(on).of_face(0)),
            (true, true, LinkWait::room(on).of_face(0)),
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
            assert!(
                faces.idle_wait(&(), 10_000, [], None).is_some(),
                "a wait on the link (owed {owed}, stopped {stopped})"
            );
            assert_eq!(faces.room, [waited], "owed {owed}, stopped {stopped}");
        }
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
        let first = LinkWait::input(WaitOn::Socket(3)).of_face(0);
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
            assert_eq!(
                faces.idle_wait(&(), 10_000, [group], None),
                Some(us),
                "room {room}"
            );
            assert_eq!(faces.room, waited, "room {room}");
            assert_eq!(faces.room.room(), room, "the rows are not grown");
        }
    }

    /// What a publish that waits for a slot waits on is each link that owes its stack a write, for
    /// its input and its room, and gathering it allocates nothing: it lies in the publishing
    /// thread's frame. CONTROL: a link that owes nothing is not in it. Turned red by waits
    /// gathered into a buffer of the heap.
    #[cfg(feature = "session-unicast-accept")]
    #[cfg(wz_link_owes)]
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
        let waits = waits.expect("no peer left");
        let owe = [
            LinkWait::room(WaitOn::Socket(3)),
            LinkWait::room(WaitOn::Socket(5)),
        ];
        assert_eq!(
            *waits,
            owe[..OwingWaits::ROWS.min(owe.len())],
            "the links that owe, for their room"
        );
    }

    /// A publish waits for the input too of a link that reads ahead beside its wait, and for nothing
    /// where the peer of one left: its next pass finds the link gone. Turned red by a wait for room
    /// alone, which a peer's Close does not end, or by a wait on a link that writes nothing more.
    #[cfg(feature = "session-unicast-accept")]
    #[cfg(wz_link_owes)]
    #[test]
    fn a_publish_waits_for_the_input_of_a_link_it_reads_ahead_until_its_peer_leaves() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let on = WaitOn::Socket(3);
        for (ahead, waits) in [
            (Some(false), Some(LinkWait::room(on))),
            (Some(true), Some(LinkWait::input_or_room(on))),
            (None, None),
        ] {
            let task = local.spawn_local(async { DriverOutcome::Terminated });
            let link = Waited {
                on,
                owes: true,
                ahead,
            };
            let faces = supervisor(Link::Placed(wire_over(session(true, None), task, link)), 1);
            let gathered = faces.owing_waits().map(|waits| waits.first().copied());
            assert_eq!(gathered, waits.map(Some), "read ahead {ahead:?}");
        }
    }

    /// A placed link read ahead of a wait tells the face's read the input it then holds, which no
    /// wait on its stack finds, once its session is established: a handshake's own steps read it
    /// before. A place that holds no link, and one another holder has, is read by nobody and says so.
    /// Turned red by a link read ahead that tells nothing (`tell_held`), whose input waits for the
    /// peer's next.
    #[cfg(all(wz_link_owes, any(unix, windows)))]
    #[test]
    fn a_placed_link_read_ahead_tells_the_faces_read_what_it_holds() {
        let end = Rc::new(HeldEnd::default());
        let read = |row: &'static SiteFaceRow| match placed_from(row) {
            Link::Placed(link) => link.wire().read_ahead(ReadBy::Sender),
            _ => None,
        };
        for established in [false, true] {
            let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
            let row = site_face_row(Some(held_parts(&aborted, &ended)), &end);
            row.site.facts().tell(ReadFacts {
                established,
                ..ReadFacts::default()
            });
            let beside = row.site.lend(|_| read(row));
            assert_eq!(beside, Some(Some(false)), "another holder's");
            assert_eq!(read(row), Some(true));
            assert_eq!(row.site.facts().read().holds_input, established);
        }
        assert_eq!(read(site_face_row(None, &end)), Some(false), "no link");
    }

    /// The wait of the reader's own reply waits for the input of every link it reads on, one that owes
    /// nothing among them, and for the room of those that owe. A link that reads no more now and owes
    /// nothing is not in it, nor is one whose peer left, whose own end the reader's next step meets;
    /// the peer of the link the reply waits on ends the wait as it leaves. The CONTROL is the same
    /// links gathered for a send. Turned red by a wait for the links that owe alone, by one that a
    /// link with no room for its input ends again and again, or by another link's end that ends it.
    #[cfg(feature = "session-unicast-accept")]
    #[cfg(wz_link_owes)]
    #[test]
    fn a_readers_wait_waits_for_the_input_of_every_link_it_reads_on() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let placed = |on: usize, owes: bool, ahead: Option<bool>| {
            let task = local.spawn_local(async { DriverOutcome::Terminated });
            let on = WaitOn::Socket(on);
            Link::Placed(wire_over(
                session(true, None),
                task,
                Waited { on, owes, ahead },
            ))
        };
        let mut faces = supervisor(placed(3, true, Some(true)), 4);
        for (at, ahead) in [(1, None), (2, Some(false)), (3, Some(true))] {
            let face = TestFace {
                life: idle_life(),
                id: FaceId::try_from(at).unwrap_or(FaceId::MAX),
                link: placed(3 + at, false, ahead),
            };
            assert!(faces.place_face(at, face).is_ok(), "room for each face");
        }
        let own = LinkWait::input_or_room(WaitOn::Socket(3));
        /// The wait of a reply on the link at place `own`, with one store for every link.
        struct Reads {
            own: usize,
            store: crate::session_drive::KeptInput,
        }
        impl ReadsOn for Reads {
            fn own(&self) -> usize {
                self.own
            }

            fn read(
                &self,
                _: usize,
                read: &mut dyn FnMut(&dyn InputStore) -> Option<bool>,
            ) -> Option<bool> {
                read(&self.store)
            }
        }
        let gathered = |own: Option<usize>| {
            let reads = own.map(|own| Reads {
                own,
                store: crate::session_drive::KeptInput::of(0),
            });
            let reads = reads.as_ref().map(|reads| reads as &dyn ReadsOn);
            faces.links.owing_waits(&faces.table, reads)
        };
        assert_eq!(*gathered(None).expect("no peer left"), [own], "CONTROL");
        let waits = [own, LinkWait::input(WaitOn::Socket(6))];
        assert_eq!(
            *gathered(Some(0)).expect("the reply's link stands"),
            waits[..OwingWaits::ROWS.min(waits.len())]
        );
        assert!(gathered(Some(1)).is_none(), "its own link's peer left");
    }

    /// A row read on into a store says once that its link holds input its read was not told of, and a
    /// row whose place another holder has, or that holds no link, is neither read on nor taken back
    /// into, so no step reads its link before what the store keeps. Turned red by a row that says so at
    /// each look, or by one that answers a link it did not reach as taken back.
    #[cfg(all(wz_link_owes, any(unix, windows)))]
    #[test]
    fn a_row_is_read_on_and_taken_back_into_by_the_holder_of_its_place() {
        let store = crate::session_drive::KeptInput::of(64);
        let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
        let end = Rc::new(HeldEnd::default());
        let row = site_face_row(Some(held_parts(&aborted, &ended)), &end);
        row.site.facts().tell(ReadFacts {
            established: true,
            ..ReadFacts::default()
        });
        let both = |row: &SiteFaceRow| {
            let (told, more) = read_row_ahead(row, &store);
            (told, more.is_some(), take_row_back(row, &store))
        };
        let beside = row.site.lend(|_| both(row));
        assert_eq!(beside, Some((false, false, false)), "another holder's");
        assert_eq!(both(row), (true, true, true));
        assert_eq!(both(row), (false, true, true), "told already");
        assert_eq!(
            both(site_face_row(None, &end)),
            (false, false, false),
            "no link"
        );
    }

    /// What a send waits for on a link it has no room on: the room of the stack while the link owes
    /// it a frame, nothing where the stack takes the last of it as it is asked, and what no wait names
    /// where the link owes nothing, names no wait, or failed. Turned red by a wait for the room of a
    /// link whose stack failed its write, which ends at once again and again.
    #[cfg(wz_link_owes)]
    #[test]
    fn a_send_waits_for_the_room_of_a_link_that_goes_on_owing() {
        struct Owing {
            left: Cell<u8>,
            fails: bool,
            on: Option<WaitOn>,
        }

        impl SessionDatagramLink for Owing {
            fn service(&self) {}

            fn next_unit(&self) -> Option<crate::session_drive::HeldUnit> {
                None
            }

            fn unit_over(
                &self,
                _unit: crate::session_drive::HeldUnit,
                _after: crate::session_drive::AfterUnit,
            ) -> bool {
                false
            }

            fn owes_write(&self) -> bool {
                self.left.get() != 0
            }

            fn write_owed_now(&self) -> Result<(), LostCause> {
                self.left.set(self.left.get().saturating_sub(1));
                if self.fails {
                    return Err(LostCause::PeerClosed);
                }
                Ok(())
            }

            fn input_wait(&self) -> Option<WaitOn> {
                self.on
            }
        }

        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let on = WaitOn::Socket(3);
        for (left, fails, names, owed) in [
            (2, false, Some(on), RoomOwed::On(on)),
            (1, false, Some(on), RoomOwed::Written),
            (0, false, Some(on), RoomOwed::Unnamed),
            (2, true, Some(on), RoomOwed::Unnamed),
            (2, false, None, RoomOwed::Unnamed),
        ] {
            let task = local.spawn_local(async { DriverOutcome::Terminated });
            let link = Owing {
                left: Cell::new(left),
                fails,
                on: names,
            };
            let wire = wire_over(session(true, None), task, link);
            assert_eq!(wire.room_owed(), owed, "{left} left, fails {fails}");
        }
    }

    /// More links owing a write than [`OwingWaits`] holds, each keeping its rest in its own slot,
    /// fill the waits from the first that owes, the wait being for the first, and the rest are left
    /// to the write after it. Turned red by a gathering that names the excess as a fault or loses the
    /// first link that owes.
    #[cfg(feature = "session-unicast-accept")]
    #[cfg(wz_link_owes)]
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
        let waits = faces.owing_waits().expect("no peer left");
        assert_eq!(waits.len(), OwingWaits::ROWS, "as many as the room holds");
        assert_eq!(
            waits.first(),
            Some(&LinkWait::room(WaitOn::Socket(3))),
            "the first link that owes"
        );
    }

    /// Rows holding `links`, with room for them alone.
    fn rows_of(links: &[LinkWait]) -> WaitRows {
        let mut rows = WaitRows::reserved(links.len()).expect("the test's heap");
        for link in links {
            assert!(rows.put(*link));
        }
        rows
    }

    /// A wait on links is the stack's for the whole time, and leaves its rows as they were made.
    /// A wait with no rows sleeps its bound, and no wait asks nothing. Turned red by a wait that
    /// bounds the links' wait short of its time, a sleep made a wait, or no wait made one.
    #[test]
    fn a_wait_on_links_is_the_stacks_for_the_whole_time() {
        let link = LinkWait::input(WaitOn::Socket(3));
        let asked = Asked::default();
        let mut rows = rows_of(&[link]);
        wait_rows(&asked, &mut rows, Some(10_000), |_| panic!("no sleep"));
        assert_eq!(asked.entries.load(Ordering::Relaxed), 1);
        assert_eq!(asked.us.load(Ordering::Relaxed), 10_000);
        assert_eq!(rows, [link]);
        rows.clear();
        let slept = Cell::new(None);
        let found = wait_rows(&asked, &mut rows, Some(7), |us| slept.set(Some(us)));
        assert_eq!((found, slept.get()), (0, Some(7)), "a sleep finds nothing");
        let found = wait_rows(&asked, &mut rows, None, |_| panic!("no sleep"));
        assert_eq!(found, 0, "no wait finds nothing");
        assert_eq!(
            asked.entries.load(Ordering::Relaxed),
            1,
            "nor asks the stack"
        );
    }

    /// A wait asks its stack which entries were ready only in a build that reads them (`listen`
    /// or `group`), and answers how many it found; a build without either asks for the plain
    /// wait and answers every entry. Both leave the rows whole. Turned red by an arm that asks the
    /// other call, or a build without ports that cuts its rows to what was found ready.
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
        let mut rows = rows_of(&[link]);
        let found = wait_rows(&stack, &mut rows, Some(10_000), |_| panic!("no sleep"));
        assert_eq!(rows, [link], "CONTROL: the rows kept whole");
        let asked = (
            stack.plain.load(Ordering::Relaxed),
            stack.ready.load(Ordering::Relaxed),
        );
        if cfg!(any(feature = "listen", feature = "group")) {
            assert_eq!(asked, (0, 1), "the wait that tells what was ready");
            assert_eq!(found, 0, "nothing was found ready");
        } else {
            assert_eq!(asked, (1, 0), "the plain wait");
            assert_eq!(found, 1, "every entry, as it was made");
        }
    }

    /// A wait keeps its rows whole and puts the entries its stack found ready first, answering how
    /// many, so the same rows serve the next wait on them whole: what a read that leads the
    /// session's reads waits on across its passes.
    ///
    /// # Control
    ///
    /// The entry found ready is named. A wait that cut its rows to what it found reds their
    /// length, and the second wait would wait on one entry; a count read off the rows rather than
    /// the stack's answer reds the second wait's.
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
        let mut rows = rows_of(&[first, last]);
        let found = wait_rows(&stack, &mut rows, Some(10_000), |_| panic!("no sleep"));
        assert_eq!(rows[..found], [last], "CONTROL: the entry found ready");
        assert_eq!(rows.len(), 2, "the rows kept whole");
        let found = wait_rows(&stack, &mut rows, Some(10_000), |_| panic!("no sleep"));
        assert_eq!(found, 0, "the next wait found nothing");
        assert_eq!(rows.len(), 2, "and waited on both");
    }

    /// A network whose ports answer each ask for a connection with `.0`, writing no link.
    #[cfg(feature = "listen")]
    struct AcceptSaysPorts(Taken);

    #[cfg(feature = "listen")]
    impl SessionLinks for AcceptSaysPorts {
        type Body = HeapBody;
        type Pump = OwnedHeapLink;
        type Dial = Answer;
        type Group = crate::group_transport::NoGroup;
        type Listener = AcceptSays;
        type Waits = crate::session_drive::NoWaits;

        fn groups_apart(&self) -> crate::group_transport::GroupsApart {
            crate::group_transport::GroupsApart::ByNothing
        }

        fn waits(&self) -> Self::Waits {
            crate::session_drive::NoWaits
        }

        fn open_acceptor_in(
            &self,
            _port: u16,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_initiator_in(
            &self,
            _to: Locator,
            _: &mut dyn BodyPlace<HeapBody>,
        ) -> Result<(), LinkOpenError> {
            Err(LinkOpenError::Unsupported)
        }

        fn open_listener(&self, _at: Locator) -> Result<AcceptSays, LinkOpenError> {
            Ok(AcceptSays(self.0))
        }
    }

    /// A port that answers each ask for a connection with `.0`, writing no link: `Link` only under
    /// a holder that owns nothing written in its place (`HoldsNone`), as `Link` states the place
    /// written.
    #[cfg(feature = "listen")]
    struct AcceptSays(Taken);

    #[cfg(feature = "listen")]
    impl LinkListener<HeapBody> for AcceptSays {
        fn local(&self) -> Locator {
            Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)))
        }

        fn accept_in(&self, _: &mut dyn BodyPlace<HeapBody>) -> Taken {
            self.0
        }
    }

    /// A connection the stack had no buffer for, or the memory no room for, leaves the port that
    /// took it standing, asked again at the next step; a port whose accept failed otherwise is
    /// let go (the CONTROL). Turned red by `accept_at` reading a connection the memory had no
    /// room for as a broken port, which would stop listening on it.
    #[cfg(feature = "listen")]
    #[test]
    fn a_connection_the_memory_had_no_room_for_leaves_its_port_standing() {
        for (refused, stands) in [
            (LinkOpenError::NoMemory, true),
            (LinkOpenError::Exhausted, true),
            (LinkOpenError::Refused, false),
        ] {
            let mut faces = says_port(Taken::of(refused));
            let accepted = faces.accept_at(0);
            assert_eq!(
                matches!(accepted, Some(Accepted::Idle)),
                stands,
                "{refused:?}"
            );
            assert_eq!(
                matches!(accepted, Some(Accepted::Broken(0))),
                !stands,
                "{refused:?}"
            );
        }
    }

    /// A port listened on, row 0, whose stack answers each ask with `says`.
    #[cfg(feature = "listen")]
    fn says_port(says: Taken) -> Supervised<AcceptSaysPorts> {
        let mut faces: Supervised<AcceptSaysPorts> = Supervised::new(
            AcceptSaysPorts(says),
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
        faces
    }

    /// A port whose stack wrote no link took nothing: the ask is idle and the port stands, and one
    /// gone for good is asked no more, its row the session's to judge. A stack writes its place exactly
    /// when it answers `Link` (`LinkListener::accept_in`), so no answer of a link unwritten is
    /// asked here. Turned red by an `accept_at` that answers `Link` or `Broken` for a port that
    /// found nothing, and by a `Gone` that leaves the port listening or lets its row go unjudged.
    #[cfg(feature = "listen")]
    #[test]
    fn a_port_that_wrote_no_link_took_nothing_and_one_gone_is_left_to_the_session() {
        let mut faces = says_port(Taken::Nothing);
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert!(faces.listens(), "the port stands");
        let mut faces = says_port(Taken::Gone);
        assert!(matches!(faces.accept_at(0), Some(Accepted::Broken(0))));
        assert!(!faces.links.ports_listening(), "the broken port is no port");
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert!(faces.listens(), "its row waits for the session");
        #[cfg(feature = "listen-in-background")]
        {
            use wz_session_core::link_life::{OpenRetry, PaceRule};

            assert!(faces.links.port_stood(0) && !faces.links.port_retried(0));
            assert!(faces.links.port_refused(0, |kept| {
                assert!(kept.is_none(), "its first loss has no pace yet");
                let pace = RetryPace::from(OpenRetry::Endless, PaceRule::PICO, 0);
                Some((pace, 5))
            }));
            assert!(faces.links.port_stood(0) && faces.links.port_retried(0));
            assert_eq!(faces.links.port_due_again(4), None);
            assert_eq!(faces.links.port_due_again(5), Some(0));
        }
        faces.links.let_go_port(0);
        assert!(!faces.listens(), "CONTROL: the session let go of it");
    }

    /// A holder that hands the accept a place of its own and owns nothing written there: a stack
    /// that answers `Link` under it leaves no link any holder holds.
    #[cfg(feature = "listen")]
    struct HoldsNone;

    #[cfg(feature = "listen")]
    impl crate::session_drive::MadeHold<HeapBody> for HoldsNone {
        type Made = ();

        fn open<T>(
            &mut self,
            _: &<crate::link_cells::OneTask as crate::link_cells::CountKind>::Cells,
            open: impl FnOnce(&mut dyn BodyPlace<HeapBody>) -> Result<(bool, T), LinkOpenError>,
        ) -> Result<(Option<()>, T), LinkOpenError> {
            let mut place = core::mem::MaybeUninit::<HeapBody>::uninit();
            let (_, value) = open(&mut place)?;
            Ok((None, value))
        }
    }

    /// A stack that answers `Link` for a link its holder holds none of took nothing: the ask is
    /// idle and the port stands; the CONTROL is a port gone for good under the same holder, let go
    /// of. Turned red by an `accept_at` that answers `Link` or `Broken` where the holder holds no
    /// link (its `(_, Taken::Link | Taken::Nothing)` arm), which the walk would take as a face
    /// with no link or a port lost.
    #[cfg(feature = "listen")]
    #[test]
    fn a_link_answered_that_no_holder_holds_was_not_taken() {
        let mut faces = says_port(Taken::Link);
        assert!(matches!(
            faces.links.accept_at(0, true, &mut HoldsNone),
            Some(Accepted::Idle)
        ));
        assert!(faces.listens(), "the port stands");
        let mut faces = says_port(Taken::Gone);
        assert!(matches!(
            faces.links.accept_at(0, true, &mut HoldsNone),
            Some(Accepted::Broken(0))
        ));
        assert!(!faces.links.ports_listening(), "the broken port is no port");
    }

    /// A port's wait names its row, one past it in a tag held in the room the entry's flags leave,
    /// and no other entry names one: the read asks the port a wait found ready by that row alone
    /// (`PortsFound`). A row past what the tag holds names none. CONTROL: the entry is no larger
    /// than what it waits on and its flags. Turned red by a tag that drops the row or the one past
    /// it (`LinkWait::port_row` off by one), or a link's entry that names a port.
    #[test]
    fn a_ports_wait_names_its_row_and_no_other_entry_names_one() {
        let on = WaitOn::Socket(9);
        assert_eq!(LinkWait::port(on, 0, false).port_row(), Some(0));
        assert_eq!(LinkWait::port(on, 3, true).port_row(), Some(3));
        assert!(
            LinkWait::port(on, 3, true).room,
            "a port's wait for room too"
        );
        assert_eq!(
            LinkWait::port(on, crate::session_drive::PORT_ROWS - 1, false).port_row(),
            Some(crate::session_drive::PORT_ROWS - 1)
        );
        assert_eq!(
            LinkWait::port(on, crate::session_drive::PORT_ROWS, false).port_row(),
            None,
            "a row past the tag names no port"
        );
        for link in [
            LinkWait::input(on),
            LinkWait::input_or_room(on),
            LinkWait::room(on),
        ] {
            assert_eq!(link.port_row(), None, "{link:?}");
        }
        assert_eq!(
            core::mem::size_of::<LinkWait>(),
            core::mem::size_of::<WaitOn>() + core::mem::align_of::<WaitOn>(),
            "CONTROL: the tag takes no room of its own"
        );
    }

    /// A face's entry names its row as a port's does, a row past what a port's tag holds among
    /// them, in a wait gathered over the faces whatever the face owes. Turned red by an entry
    /// gathered with no row (`LinkWait::of_face` unread in `FaceEntry::of`), or by a face's tag
    /// as narrow as a port's.
    #[test]
    fn a_faces_wait_names_its_row() {
        let on = WaitOn::Socket(3);
        assert_eq!(LinkWait::input(on).of_face(4).face_row(), Some(4));
        assert_eq!(LinkWait::input(on).of_face(4).port_row(), None);
        assert_eq!(
            LinkWait::input(on)
                .of_face(crate::session_drive::PORT_ROWS)
                .face_row(),
            Some(crate::session_drive::PORT_ROWS),
            "a face's row past a port's tag"
        );
        assert_eq!(
            LinkWait::input(on)
                .of_face(crate::session_drive::FACE_ROWS - 1)
                .face_row(),
            Some(crate::session_drive::FACE_ROWS - 1)
        );
        assert_eq!(
            LinkWait::input(on)
                .of_face(crate::session_drive::FACE_ROWS)
                .face_row(),
            None,
            "a row past the tag names no face"
        );
        assert_eq!(LinkWait::port(on, 2, false).face_row(), None);
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let group = LinkWait::input(WaitOn::Socket(9));
        for (owes, room) in [(false, 2), (true, 2), (false, 1)] {
            let link = Link::Placed(waited_wire(&local, on, owes));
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
            assert!(faces.idle_wait(&(), 10_000, [group], None).is_some());
            assert_eq!(
                faces.room.first().and_then(LinkWait::face_row),
                Some(0),
                "the face's entry names its row (owes {owes}, room {room})"
            );
            faces.waited(0);
        }
    }

    /// The ports a read's wait found ready are asked lowest row first, each until it is passed,
    /// whatever order they were marked in, a mark made twice asked once; a row past the ports'
    /// words names none, and nothing marked asks none. Turned red by a pass that clears more than
    /// the row asked (the port after it skipped), or a mark that writes past the set's words.
    #[cfg(feature = "listen")]
    #[test]
    fn the_ports_a_wait_found_are_asked_lowest_row_first() {
        let mut found = PortsFound::NONE;
        assert_eq!(found.row(), None, "nothing marked");
        let last = crate::faces::ENDPOINT_TEXT_ROWS - 1;
        for row in [last, 2, 0, 2] {
            found.mark(row);
        }
        found.mark(crate::faces::ENDPOINT_TEXT_ROWS.next_multiple_of(64));
        let mut asked = Vec::new();
        while let Some(row) = found.row() {
            assert_eq!(found.row(), Some(row), "asked again until passed");
            asked.push(row);
            found.pass();
        }
        let mut expected = vec![0, 2, last];
        expected.sort_unstable();
        expected.dedup();
        assert_eq!(asked, expected);
        assert_eq!(found, PortsFound::NONE, "every mark passed");
    }

    /// An entry the session's own turn reads names no face and no port, waits for input alone,
    /// and is the only kind that owes the turn. Turned red by a constructor that leaves the flag
    /// set on a link's or a port's entry, or a turn's entry that names a row.
    #[test]
    fn an_entry_for_the_sessions_turn_owes_it_and_names_no_row() {
        let on = WaitOn::Socket(5);
        let turn = LinkWait::for_turn(on);
        assert!(turn.owes_turn);
        assert!(turn.input && !turn.room, "{turn:?}");
        assert_eq!((turn.face_row(), turn.port_row()), (None, None));
        for other in [
            LinkWait::input(on),
            LinkWait::input_or_room(on),
            LinkWait::room(on),
            LinkWait::port(on, 1, false),
            LinkWait::input(on).of_face(3),
        ] {
            assert!(!other.owes_turn, "{other:?}");
        }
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
        let wait = faces.idle_wait(&(), 10_000, [], None);
        assert_eq!(
            faces.room,
            [LinkWait::port(WaitOn::Socket(9), 0, false)],
            "the read waits on the port"
        );
        faces.wait_found(wait, &NoneReady);
        for _ in 0..3 {
            assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        }
        let wait = faces.idle_wait(&(), 10_000, [], None);
        faces.wait_found(wait, &crate::session_drive::NoWaits);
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

    /// The ports' rows a session's open makes are the arena's, as many as its plan laid out in the
    /// bytes it lays out for them (`ListenRows::lent_bytes`), the arena no longer than those: a port
    /// past them is refused, the stack not asked, and the ports listened on stay. CONTROL: each
    /// port the rows hold is listened on. Turned red by rows made of more bytes than the plan
    /// counts (`ListenRows::placed`, `lent_port_bytes`; a build with debug assertions stops
    /// there), or a supervisor of laid rows that keeps a port past them.
    #[cfg(feature = "listen")]
    #[test]
    fn a_port_past_the_rows_the_open_lent_is_refused() {
        use core::ptr::NonNull;

        #[repr(C, align(16))]
        struct Memory([u8; 1024]);

        let bytes = ListenRows::<Empty, Lent>::lent_bytes(2).expect("two rows' bytes");
        assert!(
            bytes > 0 && bytes <= 1024,
            "CONTROL: the rows fit the memory"
        );
        let mut memory = Memory([0; 1024]);
        let at = || Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447)));
        {
            // SAFETY: the memory is aligned as an arena's spans start, 1024 zero bytes long, used by
            // nothing else, and outlives the arena and the supervisor, dropped at this block's end.
            let arena =
                unsafe { Arena::over_zeroed(NonNull::from(&mut memory).cast::<u8>(), bytes) };
            // SAFETY: the one table asked lies at the arena's start, inside its bytes.
            let laid = unsafe { Laid::over(&arena, bytes) };
            let ports = ListenRows::<Empty, Lent>::placed(&laid, At::START, 2);
            let mut links: LinkSupervisor<Ports, TestFace, OneTask, Lent> =
                made_at_its_place(Ports(Rc::new(Cell::new(0)), true), ports);
            assert_eq!(
                links.listen(at(), "", 0, None),
                Ok(()),
                "CONTROL: the first port"
            );
            assert_eq!(
                links.listen(at(), "", 1, None),
                Ok(()),
                "CONTROL: the second port"
            );
            assert_eq!(
                links.listen(at(), "", 2, None),
                Err(LinkOpenError::Exhausted),
                "a third port has no row"
            );
            assert_eq!(links.listening().count(), 2, "the two ports stay");
        }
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
        let wait = faces.idle_wait(&(), 10_000, [], None);
        faces.wait_found(wait, &NoneReady);
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(
            asked.get(),
            1,
            "CONTROL: asked once before any wait, and not after one that found nothing"
        );
        let port = LinkWait::port(WaitOn::Socket(9), 0, false);
        let look = faces.idle_wait(&(), 0, [], None);
        assert!(
            look == Some(0) && faces.room == [port],
            "a read bounded at nothing looks at the port for no time"
        );
        faces.wait_found(look, &crate::session_drive::NoWaits);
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
        faces.idle_wait(&(), 10_000, [], None);
        assert!(
            faces.room.is_empty(),
            "the read has no room to wait on the port"
        );
        faces.waited(0);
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
        assert!(
            matches!(faces.accept_at(0), Some(Accepted::Idle)),
            "the port is let go of, its row free"
        );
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
        faces.end_faces(&mut ());
        assert!(!faces.listens(), "the port went with the links");
        assert!(faces.accept_at(0).is_none(), "no port is asked");

        #[cfg(feature = "listen-in-background")]
        {
            let pace = RetryPace::from(
                wz_session_core::link_life::OpenRetry::Endless,
                wz_session_core::link_life::PaceRule::PICO,
                0,
            );
            assert!(faces.links.port_refused(1, |_| Some((pace, 100))));
            assert!(faces.listens(), "CONTROL: a port kept to listen on again");
            faces.end_faces(&mut ());
            assert!(!faces.listens(), "the port kept apart went too");
            assert_eq!(faces.links.ports_again_at(), None);
        }
    }

    /// A port refused after the session listened on it and listened on again at a time is due
    /// then and not before, asked for nothing meanwhile, and the port the stack gives for it takes
    /// its place, keeping its pace while its open is under way and letting it go once it listens.
    /// The CONTROL is the port's place: one port the whole time. Turned red by a port listened on
    /// again pushed beside the refused one, a pace let go of before the port listens, a port due
    /// before its time, one asked for a connection while it waits, and one that has the session
    /// stepped at once while it waits (`ports_to_ask` answering for it). The refused port lets go
    /// of its listener at once, so the one the stack gives again takes the room it held: each
    /// listener holds a clone of `open`, beside the test's and the network's. Turned red by a
    /// refused listener kept until the port is listened on again.
    #[cfg(feature = "listen-in-background")]
    #[test]
    fn a_port_listened_on_again_is_due_at_its_time_and_takes_the_refused_ones_place() {
        let open = Rc::new(Cell::new(PortOpen::UnderWay));
        let (mut faces, asked) = late_port(&open);
        assert_eq!(
            Rc::strong_count(&open),
            3,
            "CONTROL: the port holds its listener"
        );
        open.set(PortOpen::Refused(LinkOpenError::Refused));
        assert!(matches!(faces.accept_at(0), Some(Accepted::Refused(0, _))));
        assert_eq!(
            Rc::strong_count(&open),
            2,
            "the refused port let go of its listener"
        );
        let pace = RetryPace::from(
            wz_session_core::link_life::OpenRetry::Endless,
            wz_session_core::link_life::PaceRule::PICO,
            0,
        );
        assert!(faces.links.port_refused(0, |kept| {
            assert_eq!(kept, None, "refused for the first time");
            Some((pace, 100))
        }));
        assert_eq!(faces.links.port_due_again(99), None);
        assert_eq!(faces.links.port_due_again(100), Some(0));
        assert_eq!(faces.links.ports_again_at(), Some(100));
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
        assert_eq!(
            Rc::strong_count(&open),
            3,
            "the port holds the listener it was given again"
        );
        assert_eq!(faces.links.port_due_again(u64::MAX), None);
        open.set(PortOpen::Listening);
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 1, "the port that listens is asked");
        let _ = faces.links.port_refused(0, |kept| {
            assert_eq!(kept, None, "the pace let go of once the port listened");
            None
        });
    }

    /// The ports' next try is the earliest row to be listened on again through every change of a
    /// row: a refusal kept (the port's first and a later one, its pace read back), the port
    /// listened on again, the port let go of once its pace is over, and the rows cleared with the
    /// links. CONTROL: the port is refused at its open. Turned red by any of those changes that
    /// leaves the word as it was (a change of the rows that ends with no `Ports::settle`).
    #[cfg(feature = "listen-in-background")]
    #[test]
    fn a_ports_next_try_is_written_by_every_change_of_its_row() {
        let pace = RetryPace::from(
            wz_session_core::link_life::OpenRetry::Endless,
            wz_session_core::link_life::PaceRule::PICO,
            0,
        );
        let open = Rc::new(Cell::new(PortOpen::UnderWay));
        let (mut faces, _asked) = late_port(&open);
        open.set(PortOpen::Refused(LinkOpenError::Refused));
        assert!(
            matches!(faces.accept_at(0), Some(Accepted::Refused(0, _))),
            "CONTROL: the port's open is refused"
        );
        assert_eq!(
            faces.links.ports_again_at(),
            None,
            "CONTROL: nothing to retry yet"
        );

        let kept = faces.links.port_refused(0, |kept| {
            assert_eq!(kept, None, "refused for the first time");
            Some((pace, 100))
        });
        assert!(kept, "a first refusal is kept to listen on again");
        assert_eq!(faces.links.ports_again_at(), Some(100), "a first refusal");
        assert_eq!(faces.links.port_due_again(99), None);
        assert_eq!(faces.links.port_due_again(100), Some(0));

        open.set(PortOpen::UnderWay);
        faces
            .listen(
                Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                None,
            )
            .expect("the port is listened on again");
        assert_eq!(
            faces.links.ports_again_at(),
            None,
            "a port listened on again"
        );
        assert_eq!(faces.links.port_due_again(u64::MAX), None);

        open.set(PortOpen::Refused(LinkOpenError::Refused));
        assert!(matches!(faces.accept_at(0), Some(Accepted::Refused(0, _))));
        assert!(faces.links.port_refused(0, |kept| {
            assert_eq!(
                kept,
                Some(pace),
                "the pace kept while the port was under way"
            );
            Some((pace, 300))
        }));
        assert_eq!(faces.links.ports_again_at(), Some(300), "a later refusal");

        assert!(!faces.links.port_refused(0, |_| None), "the pace is over");
        assert_eq!(faces.links.ports_again_at(), None, "a port let go of");
        assert!(!faces.listens(), "the port's row is free");

        #[cfg(feature = "listen-in-background")]
        {
            assert!(faces.links.port_refused(1, |_| Some((pace, 500))));
            assert_eq!(faces.links.ports_again_at(), Some(500), "a port kept apart");
            faces.end_faces(&mut ());
            assert_eq!(faces.links.ports_again_at(), None, "the rows cleared");
        }
    }

    /// Whether the session holds a port reads its rows: none before it listens, the one it listens
    /// on after, and a hold of no port changes nothing. Turned red by a reading that finds a port
    /// in an empty row, or misses the one listened on (`LinkSupervisor::holds_ports`).
    #[cfg(feature = "listen")]
    #[test]
    fn a_session_holds_a_port_once_it_listens_on_one() {
        let mut faces: Supervised<Ports> = Supervised::new(
            Ports(Rc::new(Cell::new(0)), false),
            TestFace {
                life: idle_life(),
                id: 100,
                link: Link::Idle,
            },
            1,
            2,
        )
        .expect("the heap holds two waits");
        assert!(!faces.links.holds_ports(), "no port before the listen");
        let moves = faces.moves();
        faces.links.hold_ports(true);
        assert_eq!(faces.moves(), moves, "with no port, a hold changes nothing");
        faces
            .listen(
                Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], 7447))),
                None,
            )
            .expect("the port is bound");
        assert!(faces.links.holds_ports(), "the port listened on is held");
    }

    /// Held ports have no connection taken off them, give the read no wait and ask it for no look
    /// again, and are not a port to ask (`ports_to_ask`): a connection waits on its port, and a
    /// read that waits on nothing else does not spin on it. Let go, the port is asked and waited
    /// on as before. Each change of the hold is a move of the ports; holding them again is none.
    /// CONTROL: before the hold, the port, asked at every look, is asked and waited on. Turned red
    /// by a held port that is asked (`accept_at`), waited on or looked at again
    /// (`LinkSupervisor::put_session_waits`), or counted to ask, or by a hold that is not let go.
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
        let port = LinkWait::port(WaitOn::Socket(9), 0, false);
        // The wait a read makes now, handed back.
        let wait_of = |faces: &mut Supervised<Ports>| {
            let wait = faces.idle_wait(&(), 10_000, [], None);
            let on_port = wait.is_some() && faces.room == [port];
            faces.waited(0);
            (on_port, wait.is_none())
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
            (false, false),
            "no wait names it, and no look again is asked for it: the read sleeps its bound"
        );

        faces.links.hold_ports(false);
        assert_ne!(faces.moves(), moves, "letting go is a move of the ports");
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 2, "let go, the port is asked");
        assert_eq!(wait_of(&mut faces), (true, false), "and waited on");
    }

    /// The states whose ports give a wait nothing: a refused port's in either hold, a listening
    /// one's while the ports are held, and never that of a port whose open is under way. Turned red
    /// by a mask that misses a state, or one that reads the hold for an open under way.
    #[cfg(feature = "listen")]
    #[test]
    fn a_held_port_is_quiet_while_it_listens_and_a_refused_one_always() {
        let quiet = |state: PortState| {
            [false, true].map(|held| PortState::quiet(held).wrapping_shr(state.place()) & 1 != 0)
        };
        assert_eq!(quiet(PortState::Listening), [false, true]);
        assert_eq!(quiet(PortState::UnderWay), [false, false]);
        assert_eq!(quiet(PortState::Refused), [true, true]);
        #[cfg(feature = "listen-in-background")]
        assert_eq!(quiet(PortState::Again(7)), [true, true]);
    }

    /// A port held apart is asked for no connection while the other port is asked, and is asked
    /// again once let go; a hold apart is a move of the ports, and one that changes nothing is
    /// none (`LinkSupervisor::hold_rows`). CONTROL: both ports are asked before
    /// the hold. Turned red by a hold apart that `Listening::held_by` does not read, or one that
    /// holds every port.
    #[cfg(feature = "listen-set")]
    #[test]
    fn a_port_held_apart_is_not_asked_while_the_other_is() {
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
        let at = |port: u16| Locator::tcp(core::net::SocketAddr::from(([127, 0, 0, 1], port)));
        faces
            .links
            .listen(at(7447), "", 0, None)
            .expect("the first port is bound");
        faces
            .links
            .listen(at(7448), "", 1, None)
            .expect("the second port is bound");
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert!(matches!(faces.accept_at(1), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 2, "CONTROL: both ports are asked");

        let first = |row: usize| row == 0;
        let moves = faces.moves();
        faces.links.hold_rows(first);
        assert_ne!(faces.moves(), moves, "a hold apart is a move of the ports");
        let moves = faces.moves();
        faces.links.hold_rows(first);
        assert_eq!(faces.moves(), moves, "held apart again, nothing moves");
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 2, "the port held apart is asked for nothing");
        assert!(matches!(faces.accept_at(1), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 3, "the other port is asked");
        assert!(faces.ports_to_ask(), "and counted to ask");
        assert!(faces.idle_wait(&(), 10_000, [], None).is_some());
        let other = LinkWait::port(WaitOn::Socket(9), 1, false);
        assert_eq!(faces.room, [other], "a wait names the other port alone");
        faces.waited(0);

        faces.links.hold_rows(|_| false);
        assert!(matches!(faces.accept_at(0), Some(Accepted::Idle)));
        assert_eq!(asked.get(), 4, "let go, the port is asked again");
    }

    /// A read's wait puts the session's half in the same rows as the faces' half, after it: the
    /// port after the face. Where a face holds input, the rows are cleared and nothing of the
    /// session's half is put: the wait is none. CONTROL: the faces' half alone is the face. Turned
    /// red by a session's half put before the faces' or in other rows
    /// (`LinkSupervisor::put_session_waits`), or a face's half that leaves its entries behind held
    /// input (`put_face_entries`).
    #[cfg(feature = "listen")]
    #[test]
    fn a_reads_wait_puts_the_sessions_half_after_the_faces_in_the_same_rows() {
        let mut faces: Supervised<Ports> = Supervised::new(
            Ports(Rc::new(Cell::new(0)), false),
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
        let port = LinkWait::port(WaitOn::Socket(9), 0, false);
        let face = LinkWait::input(WaitOn::Socket(3)).of_face(1);
        let entry = || FaceEntry::Wait {
            on: face,
            #[cfg(wz_link_steps)]
            left_ms: None,
        };
        assert_eq!(
            put_face_entries(&mut faces.room, [entry()]),
            Some((false, u64::MAX))
        );
        assert_eq!(
            faces.room,
            [face],
            "CONTROL: the faces' half alone is the face"
        );
        let Supervised {
            links, room, table, ..
        } = &mut faces;
        let (look, _, _) = links.put_session_waits(room, WaitedFaces::every(&*table), [], false);
        assert!(!look, "both fit");
        assert_eq!(
            *room,
            [face, port],
            "the port after the face, in the same rows"
        );
        room.clear();

        assert_eq!(
            put_face_entries(&mut faces.room, [entry(), FaceEntry::Holds]),
            None,
            "held input: no wait"
        );
        assert!(faces.room.is_empty(), "and nothing of the faces' half left");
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
        assert!(!faces.links.ports.held(), "nor is it kept");
    }

    /// A wake beside the links joins the wait they make, after them; a sleep to the next dial
    /// becomes a wait on the wake for the same time, and so does the sleep of a read the links give
    /// nothing to wait for, for the read's whole bound. CONTROL: without it the same faces sleep.
    /// Turned red by a wake that is left out of a sleep, which the program's word and the read
    /// task's stop could then not end, or by a read with time left that makes no wait.
    #[test]
    fn a_wake_beside_the_links_joins_their_wait_and_ends_a_sleep() {
        let wake = LinkWait::input(WaitOn::Wake(5));
        let mut faces = supervisor(Link::Idle, 1);
        set_life(&mut faces, backing_off());
        assert_eq!(
            faces.idle_wait(&(), 4_000, [], None),
            Some(4_000),
            "CONTROL: a sleep to the next dial, its row's due"
        );
        assert!(faces.room.is_empty(), "CONTROL: a sleep");
        assert_eq!(
            faces.idle_wait(&(), 4_000, [], Some(wake)),
            Some(4_000),
            "the sleep's time"
        );
        assert_eq!(faces.room, [wake], "a sleep beside a wake waits on it");
        // The rows are cleared, as a read does, so the next read finds them empty.
        faces.waited(0);
        #[cfg(feature = "listen")]
        {
            set_life(&mut faces, standing_by());
            assert_eq!(
                faces.idle_wait(&(), 10_000, [], Some(wake)),
                Some(10_000),
                "for the read's whole bound"
            );
            assert_eq!(
                faces.room,
                [wake],
                "a face standing by waits on the wake alone"
            );
            faces.waited(0);
        }

        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let link = LinkWait::input(WaitOn::Socket(3)).of_face(0);
        let mut faces = supervisor(
            Link::Placed(waited_wire(&local, WaitOn::Socket(3), false)),
            1,
        );
        assert_eq!(faces.idle_wait(&(), 10_000, [], Some(wake)), Some(10_000));
        assert_eq!(faces.room, [link, wake], "the wake after the links");
    }

    /// A wait is put in the reader's own rows, not rows of its own, and those rows, cleared, serve
    /// the next wait with nothing allocated; a wait on no entry leaves them empty. CONTROL: the
    /// first wait waits on the link. Turned red by a wait put anywhere but the reader's rows, or a
    /// clear that leaves in them what the last wait waited on.
    #[test]
    fn a_wait_is_put_in_the_readers_rows_and_cleared_they_serve_the_next() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let link = LinkWait::input(WaitOn::Socket(3)).of_face(0);
        let mut faces = supervisor(
            Link::Placed(waited_wire(&local, WaitOn::Socket(3), false)),
            1,
        );
        let reserved = faces.room.as_ptr();
        assert_eq!(
            faces.idle_wait(&(), 10_000, [], None),
            Some(10_000),
            "CONTROL: the first wait waits on the link"
        );
        assert_eq!(
            faces.room,
            [link],
            "CONTROL: the first wait waits on the link"
        );
        assert!(
            core::ptr::eq(faces.room.as_ptr(), reserved),
            "the wait is put in the reader's rows"
        );
        faces.waited(0);
        assert!(faces.room.is_empty(), "the rows come back emptied");
        let (second, made) =
            crate::table_tests::allocations(|| faces.idle_wait(&(), 10_000, [], None));
        assert_eq!(second, Some(10_000));
        assert!(
            faces.room == [link] && core::ptr::eq(faces.room.as_ptr(), reserved),
            "the rows cleared serve the next wait"
        );
        assert_eq!(made, 0, "the rows cleared are the ones reserved");
        faces.waited(0);
        let mut idle = supervisor(Link::Idle, 1);
        assert_eq!(
            idle.idle_wait(&(), 0, [], None),
            None,
            "CONTROL: nothing to look at makes no wait"
        );
        assert!(
            idle.room.is_empty(),
            "a wait on no entry leaves the rows empty"
        );
    }

    /// A read bounded at nothing waits on its links all the same, for no time, so what the look
    /// finds ready is told to them as any wait's is; with nothing to look at it makes no wait.
    /// CONTROL: a bound above nothing waits on the same link for that long. Turned red by a wait
    /// bounded at nothing that is none (`wait_bound` answering `None` for rows that name
    /// something): a link a read passed over is then read again only once the links move.
    #[test]
    fn a_read_bounded_at_nothing_looks_at_its_links_for_no_time() {
        let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let link = LinkWait::input(WaitOn::Socket(3)).of_face(0);
        let mut faces = supervisor(
            Link::Placed(waited_wire(&local, WaitOn::Socket(3), false)),
            1,
        );
        assert_eq!(
            faces.idle_wait(&(), 10_000, [], None),
            Some(10_000),
            "CONTROL: a bound above nothing waits on the link for that long"
        );
        assert_eq!(faces.room, [link]);
        faces.waited(0);
        assert_eq!(
            faces.idle_wait(&(), 0, [], None),
            Some(0),
            "a read bounded at nothing looks at the link for no time"
        );
        assert_eq!(faces.room, [link]);
        faces.waited(0);

        let mut idle = supervisor(Link::Idle, 1);
        assert_eq!(
            idle.idle_wait(&(), 0, [], None),
            None,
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
        faces.end_faces(&mut ());
        assert_eq!(up_ended.get(), 1, "an established peer is told");
        assert_eq!(opening_ended.get(), 0, "a handshake under way is not");
        assert_eq!(faces.held(), 1);
        assert!(faces.face(1).is_none(), "the others go");
        assert_eq!(faces.places(), 3, "their places stay, free");
        assert!(matches!(dial(&faces).link, Link::Idle));

        faces.put_dial(0, dialing(None));
        faces.end_faces(&mut ());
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

    /// A face is made in its row where the row lies, at a place the session holds and no face
    /// does: the row lent is the place's own, and a row freed of its face takes the next, freed of
    /// its link and its dial. The dial role's place is never vacant nor freed, and a place past the
    /// table lends nothing.
    ///
    /// # Control
    ///
    /// A `vacant` that lent a held place, the dial role's or one past the table reds the `None`s; a
    /// `free` that freed the dial role's reds its `false`; a `vacant` that lent a row apart from
    /// the place reds the address comparison; a `free` that left the link reds its `Idle`.
    #[test]
    fn a_face_is_built_where_its_place_lies_and_freed_there() {
        let mut table: TestTable<TestFace> = table(face_numbered(100), 3);
        let place: *const PeerLocked<TestFace> =
            FaceTable::get(&table, 1).expect("the session holds the place");
        let made = FacePlaces::vacant(&mut table, 1).map(|row| {
            face_numbered(1).seed_into(row);
            row.link = Link::Dialing;
            row.dial.put(Dial::new(Answer(None, None)));
            row as *const PeerLocked<TestFace>
        });
        assert_eq!(made, Some(place));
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
        let freed = FaceTable::get(&table, 1).expect("the session keeps the row");
        assert!(
            matches!(freed.link, Link::Idle),
            "the link goes with the face"
        );
        assert!(freed.dial.is_none(), "and so does the dial");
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
        let mut table: TestTable<TestFace> = table(face_numbered(10), 3);
        assert!(table.let_go(2), "the taken place goes");
        // SAFETY: the maker writes the row whole, holding no face.
        let made = unsafe {
            table.take(2, face_table::FaceKind::Group, |place, _| {
                write_row::<TestFace>(place.as_mut_ptr(), None)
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

    /// The walks of the faces hand out each place that holds a face, in place order, and pass over
    /// a place the session holds with no face in it: to read, to change and beside a split face.
    ///
    /// # Control
    ///
    /// Place 2 is held and holds no face; a walk that handed out a place by its kind alone
    /// (`Placed::next`, `PlacedMut::next`, `BesideFaces::next`) reds each list.
    #[test]
    fn the_walks_of_the_faces_pass_over_a_place_with_no_face() {
        let mut table: TestTable<TestFace> = table(face_numbered(10), 4);
        for (at, id) in [(1, 11), (3, 13)] {
            let put =
                FacePlaces::vacant(&mut table, at).map(|place| face_numbered(id).seed_into(place));
            assert!(put.is_some(), "place {at} is free");
        }
        assert_eq!(
            FacePlaces::kind(&table, 2),
            Some(face_table::FaceKind::Taken),
            "CONTROL: place 2 is held"
        );
        let read: Vec<(usize, FaceId)> = FacePlaces::placed(&table)
            .map(|(at, place)| (at, place.id))
            .collect();
        assert_eq!(read, [(0, 10), (1, 11), (3, 13)], "to read");
        let changed: Vec<usize> = FacePlaces::placed_mut(&mut table)
            .map(|(at, place)| {
                place.id += 100;
                at
            })
            .collect();
        assert_eq!(changed, [0, 1, 3], "to change");
        assert_eq!(
            FacePlaces::faces(&table)
                .map(|face| face.id)
                .collect::<Vec<_>>(),
            [110, 111, 113],
            "each changed once"
        );
        let (_, beside) = FacePlaces::split_face(&mut table, 3).expect("place 3 holds a face");
        assert_eq!(
            beside.map(|other| other.id).collect::<Vec<_>>(),
            [110, 111],
            "beside a split face"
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
        let mut table: TestTable<TestFace> = table(face_numbered(10), 4);
        for (at, id) in [(1, 11), (3, 13)] {
            let put =
                FacePlaces::vacant(&mut table, at).map(|place| face_numbered(id).seed_into(place));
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
    /// The dial role's dial stays through every other place's change; a `clear` that
    /// left the row as it was reds the next face's empty row.
    #[test]
    fn a_places_row_of_the_dials_goes_with_its_face() {
        let mut table: TestTable<TestFace> = table(face_numbered(10), 3);
        let put = FacePlaces::vacant(&mut table, 1).map(|place| face_numbered(11).seed_into(place));
        assert!(put.is_some());
        for at in 0..2 {
            let place = FacePlaces::face_mut(&mut table, at).expect("a held place");
            assert!(place.dial.is_none(), "a face is put with no dial");
            place.dial.put(dialing(None));
        }
        assert!(
            FacePlaces::face(&table, 2).is_none(),
            "a free place lends no row"
        );
        assert!(FacePlaces::free(&mut table, 1));
        let put = FacePlaces::vacant(&mut table, 1).map(|place| face_numbered(12).seed_into(place));
        assert!(put.is_some());
        assert!(
            FacePlaces::face(&table, 1).is_some_and(|place| place.dial.is_none()),
            "the next face at the place holds no dial"
        );
        if let Some(place) = FacePlaces::face_mut(&mut table, 1) {
            place.dial.put(dialing(None));
        }
        for at in 0..FacePlaces::places(&table) {
            FacePlaces::let_go_place(&mut table, at);
        }
        assert!(FacePlaces::face(&table, 1).is_none(), "the others go");
        assert_eq!(
            FacePlaces::kind(&table, 1),
            None,
            "and their places with them"
        );
        assert!(
            FacePlaces::face(&table, 0).is_some_and(|place| place.dial.is_some()),
            "CONTROL: the dial role's dial stays"
        );
    }

    /// A table of one place takes no face beside the dial role's, so a session over it reads every
    /// place in that role. Turned red by a table of one place that answered it takes faces.
    #[test]
    fn a_table_of_one_place_takes_no_face_beside_the_dial_role() {
        let mut one: TestTable<TestFace, 1> = table(face_numbered(10), 1);
        const { assert!(!<TestTable<TestFace, 1> as FacePlaces<TestFace>>::TAKES) };
        const { assert!(<TestTable<TestFace> as FacePlaces<TestFace>>::TAKES) };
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
        unsafe {
            LinkSupervisor::links_at(place.as_mut_ptr()).write(Net);
            LinkSupervisor::init_beside_links(
                place.as_mut_ptr(),
                #[cfg(feature = "listen")]
                lent_ports(1),
            )
        };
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

    /// A link ends its dialing only where it is a dial: a dial's link turns to no link, and a
    /// wire and no link are left as they are. Turned red by an `end_dialing` that idles every
    /// link, or that reads no link as a dial.
    #[test]
    fn only_a_dials_link_ends_its_dialing() {
        let mut link: Link<u8, ()> = Link::Dialing;
        assert!(end_dialing(&mut link), "a dial's link");
        assert!(matches!(link, Link::Idle));
        assert!(!end_dialing(&mut link), "no link is no dial");
        assert!(matches!(link, Link::Idle));
        let mut placed: Link<u8, ()> = Link::Placed(7);
        assert!(!end_dialing(&mut placed), "a placed link is no dial");
        assert!(matches!(placed, Link::Placed(7)), "and is left as it is");
    }

    /// A face's place and its facts under two threads, every schedule of them run by the model checker.
    #[cfg(all(feature = "model", any(unix, windows)))]
    mod searches {
        use super::*;
        #[cfg(any(feature = "listen", feature = "group"))]
        use crate::atomic::AtomicUsize;
        use wz_host_sync::model::{check, check_with, scope, Search};
        use wz_host_sync::Parker;

        /// What a reader keeps of its wait from one gather to the next.
        #[cfg(any(feature = "listen", feature = "group"))]
        struct Gathered {
            rows: WaitRows,
            kept: FacesNamed,
        }

        #[cfg(any(feature = "listen", feature = "group"))]
        impl Gathered {
            /// The wait over the first `reach` of `facts`, gathered as a read's is: one look at
            /// each row, counted at the place `at` answers for it, then the entries where the looks
            /// told others.
            fn gather(&mut self, facts: &[SiteFacts], reach: &AtomicUsize, at: fn(usize) -> usize) {
                let reached = || facts.iter().take(reach.load(Ordering::Acquire)).enumerate();
                let walk = |mut put: Option<&mut FacesPut<'_>>| {
                    let mut named = FacesNamed::NO_ROW;
                    for (row, facts) in reached() {
                        let look = facts.look_row();
                        let told = if let Some(put) = put.as_deref_mut() {
                            let read = facts.read_counted(at(row), || {
                                let on = match facts.placed_wait() {
                                    PlacedWait::None => return None,
                                    PlacedWait::OwnLoop => None,
                                    PlacedWait::On(on) => Some(on),
                                };
                                Some(FaceEntry::of(
                                    row,
                                    look_of(facts, false),
                                    on,
                                    #[cfg(wz_link_steps)]
                                    None,
                                ))
                            });
                            assert!(put.put(read.entry), "no face holds input");
                            read.told
                        } else {
                            look.told
                        };
                        named = named.and(at(row), told);
                    }
                    Some(named)
                };
                let look = walk(None);
                let put = gather_faces(&mut self.rows, &mut self.kept, Some(look), |put| {
                    walk(Some(put))
                });
                assert!(put.is_some(), "no face holds input");
            }
        }

        /// A reader gathers its wait while another thread lets the link of the second row go, ends
        /// the walk before that row and places another link in the first, then rings the reader's
        /// wake: whatever the gather met, the one after the ring waits on the link placed, and the
        /// session's own entry stays. `at` is the place a row's look is counted at.
        #[cfg(any(feature = "listen", feature = "group"))]
        fn the_wait_after_a_ring_names_the_links_that_stand(at: fn(usize) -> usize) {
            check(move || {
                let facts = [SiteFacts::new(), SiteFacts::new()];
                for (facts, handle) in facts.iter().zip([3, 4]) {
                    facts.tell_wait(Some(WaitOn::Socket(handle)));
                    facts.tell_untimed();
                }
                let reach = AtomicUsize::new(facts.len());
                let rung = Parker::new();
                let wake = crate::session_drive::LinkWait::input(WaitOn::Wake(1));
                let mut reader = Gathered {
                    rows: WaitRows::reserved(3).expect("the test's heap"),
                    kept: FacesNamed::UNTOLD,
                };
                assert!(reader.rows.put(wake));
                reader.gather(&facts, &reach, at);
                scope(|threads| {
                    threads.spawn(|| {
                        facts[1].end_wait();
                        reach.store(1, Ordering::Release);
                        facts[0].tell_wait(Some(WaitOn::Socket(5)));
                        facts[0].tell_untimed();
                        rung.unpark();
                    });
                    reader.gather(&facts, &reach, at);
                    rung.park();
                    reader.gather(&facts, &reach, at);
                });
                let placed = crate::session_drive::LinkWait::input(WaitOn::Socket(5)).of_face(0);
                assert_eq!(reader.rows, [wake, placed], "the links that stand");
            });
        }

        /// No change of what the faces wait on is lost between a gather and the wait after it, in
        /// every order of the two threads: the rows told more, or the walk reached less far, so the
        /// gather after the ring reads the entries anew. Turned red by a gather that notes what the
        /// rows told after it read their entries (`gather_faces`).
        #[cfg(any(feature = "listen", feature = "group"))]
        #[test]
        fn a_link_placed_beside_a_gather_is_waited_on_after_its_ring() {
            the_wait_after_a_ring_names_the_links_that_stand(|row| row);
        }

        /// CONTROL of the test above: with the counts summed and how far the walk reached left out,
        /// the row that went takes from the sum what the other's tell adds, and the search finds the
        /// order in which the reader waits on the links that went.
        #[cfg(any(feature = "listen", feature = "group"))]
        #[test]
        #[should_panic(expected = "the links that stand")]
        fn a_sum_of_the_counts_alone_loses_a_link_placed_as_another_went() {
            the_wait_after_a_ring_names_the_links_that_stand(|_| 0);
        }

        /// The due an engine keeps the last look by.
        #[cfg(any(feature = "listen", feature = "group"))]
        type Quiet = QuietKept<crate::atomic::AtomicU64>;

        /// The due of the look `quiet` keeps, if one is.
        #[cfg(any(feature = "listen", feature = "group"))]
        fn kept(quiet: &Quiet) -> Option<u64> {
            Some(quiet.due_us()).filter(|due_us| *due_us > 1)
        }

        /// A look of the reader in the seat, which keeps the due it reads.
        #[cfg(any(feature = "listen", feature = "group"))]
        fn looks(quiet: &Quiet, due: &crate::atomic::AtomicU32) {
            quiet.begin_look();
            quiet.keep(u64::from(due.load(Ordering::Relaxed)));
        }

        /// A due is brought forward beside a look, `look`, then said so by `stir`: the look keeps the
        /// new one, or none, and the next step asks.
        #[cfg(any(feature = "listen", feature = "group"))]
        fn a_due_beside_a_look_is_not_lost(
            stir: fn(&Quiet),
            look: fn(&Quiet, &crate::atomic::AtomicU32),
        ) {
            use crate::atomic::AtomicU32;
            check(move || {
                let quiet = Quiet::none();
                let due = AtomicU32::new(900);
                scope(|threads| {
                    threads.spawn(|| {
                        due.store(100, Ordering::Relaxed);
                        stir(&quiet);
                    });
                    look(&quiet, &due);
                });
                assert_ne!(kept(&quiet), Some(900), "a due neither read nor told");
            });
        }

        /// No due brought forward beside a look is lost, in every order of the two threads. Turned red
        /// by a writer that says so before its write.
        #[cfg(any(feature = "listen", feature = "group"))]
        #[test]
        fn a_due_brought_forward_beside_a_look_is_read_by_it_or_the_next() {
            a_due_beside_a_look_is_not_lost(Quiet::stir, looks);
        }

        /// CONTROL of the test above: a writer that leaves alone a word it finds with no look kept may
        /// have read it as the look had begun, and the search finds the due lost.
        #[cfg(any(feature = "listen", feature = "group"))]
        #[test]
        #[should_panic(expected = "a due neither read nor told")]
        fn a_writer_that_leaves_a_word_with_no_look_alone_loses_its_due() {
            a_due_beside_a_look_is_not_lost(
                |quiet| {
                    if kept(quiet).is_some() {
                        quiet.stir();
                    }
                },
                looks,
            );
        }

        /// CONTROL of the test above: a look that begins once it read the due keeps the old one over
        /// what was said meanwhile.
        #[cfg(any(feature = "listen", feature = "group"))]
        #[test]
        #[should_panic(expected = "a due neither read nor told")]
        fn a_look_that_begins_after_it_read_loses_the_due() {
            a_due_beside_a_look_is_not_lost(Quiet::stir, |quiet, due| {
                let read = due.load(Ordering::Relaxed);
                quiet.begin_look();
                quiet.keep(u64::from(read));
            });
        }

        /// A read that goes on by a kept look beside a writer keeps no due that is over: `goes_on` is
        /// how it takes the look.
        #[cfg(any(feature = "listen", feature = "group"))]
        fn a_read_that_goes_on_keeps_no_due_that_is_over(goes_on: fn(&Quiet, u64) -> bool) {
            use crate::atomic::AtomicU32;
            check(move || {
                let quiet = Quiet::none();
                let due = AtomicU32::new(900);
                looks(&quiet, &due);
                assert_eq!(kept(&quiet), Some(900), "CONTROL: it stands");
                scope(|threads| {
                    threads.spawn(|| {
                        due.store(100, Ordering::Relaxed);
                        quiet.stir();
                    });
                    // Its turn reads no due again.
                    if let Some(due_us) = kept(&quiet) {
                        if goes_on(&quiet, due_us) {
                            quiet.keep(due_us);
                        }
                    }
                });
                assert_ne!(kept(&quiet), Some(900), "a due neither read nor told");
            });
        }

        /// What is moved beside a read that goes on by the last look leaves nothing kept, in every
        /// order of the two threads.
        #[cfg(any(feature = "listen", feature = "group"))]
        #[test]
        fn a_read_that_goes_on_by_a_look_moved_since_keeps_none() {
            a_read_that_goes_on_keeps_no_due_that_is_over(Quiet::goes_on);
        }

        /// CONTROL of the test above: a read that begins a look of its own there takes what was said
        /// since it read the kept one.
        #[cfg(any(feature = "listen", feature = "group"))]
        #[test]
        #[should_panic(expected = "a due neither read nor told")]
        fn a_read_that_takes_any_look_as_its_own_loses_the_due() {
            a_read_that_goes_on_keeps_no_due_that_is_over(|quiet, _| {
                quiet.begin_look();
                true
            });
        }

        /// A row at rest is woken beside a look that passes a resting row over: `wake` ends the rest,
        /// makes the row due and says so. The look turned the row, or the next one does.
        #[cfg(any(feature = "listen", feature = "group"))]
        fn a_row_woken_beside_a_look_is_turned(
            wake: fn(&crate::atomic::AtomicBool, &crate::atomic::AtomicU32, &Quiet),
        ) {
            use crate::atomic::{AtomicBool, AtomicU32};
            check(move || {
                let (rests, due, quiet) = (
                    AtomicBool::new(true),
                    AtomicU32::new(u32::MAX),
                    Quiet::none(),
                );
                let look = || {
                    quiet.begin_look();
                    let turns = !rests.load(Ordering::Acquire) && due.load(Ordering::Relaxed) == 0;
                    if !turns {
                        quiet.keep(900);
                    }
                    turns
                };
                let mut turned = scope(|threads| {
                    threads.spawn(|| wake(&rests, &due, &quiet));
                    let turned = look();
                    turned || kept(&quiet).is_none() && look()
                });
                // The step after the wake ended: nothing says so to it but the word.
                turned = turned || kept(&quiet).is_none() && look();
                assert!(turned, "a row due with no look to come");
            });
        }

        /// A row woken beside a look is turned by it or by the next, in every order of the two
        /// threads, whether the look passed its rest over or not (`FaceMarks::turned`).
        #[cfg(any(feature = "listen", feature = "group"))]
        #[test]
        fn a_row_woken_beside_a_look_is_turned_by_it_or_the_next() {
            a_row_woken_beside_a_look_is_turned(|rests, due, quiet| {
                rests.store(false, Ordering::Release);
                due.store(0, Ordering::Relaxed);
                quiet.stir();
            });
        }

        /// CONTROL of the test above: a rest let go of after the word was taken is read by no look
        /// that comes for the word.
        #[cfg(any(feature = "listen", feature = "group"))]
        #[test]
        #[should_panic(expected = "a row due with no look to come")]
        fn a_rest_let_go_of_after_the_word_loses_the_row() {
            a_row_woken_beside_a_look_is_turned(|rests, due, quiet| {
                due.store(0, Ordering::Relaxed);
                quiet.stir();
                rests.store(false, Ordering::Release);
            });
        }

        /// A link is marked before a step with no seat asks, as `asks` does, whether the kept look
        /// stands, while a reader in the seat takes the mark and keeps the due its turn left, which
        /// comes first: the step does not answer the due that is over.
        #[cfg(any(feature = "listen", feature = "group"))]
        fn a_step_beside_a_turn_answers_no_due_that_is_over(
            asks: fn(&Quiet, &crate::atomic::AtomicU32) -> Option<u64>,
        ) {
            use crate::atomic::AtomicU32;
            check(move || {
                let quiet = Quiet::none();
                looks(&quiet, &AtomicU32::new(900));
                let marked = AtomicU32::new(0);
                assert_eq!(asks(&quiet, &marked), Some(900), "CONTROL: it stands");
                marked.store(1, Ordering::Relaxed);
                let answered = scope(|threads| {
                    threads.spawn(|| {
                        quiet.begin_look();
                        if marked.swap(0, Ordering::AcqRel) != 0 {
                            quiet.keep(100);
                        }
                    });
                    asks(&quiet, &marked)
                });
                assert!(
                    answered.is_none_or(|due_us| due_us == 100),
                    "a due that is over"
                );
            });
        }

        /// A step with no seat answers no due a turn in the seat made earlier, in every order of the
        /// two: the marks are read between the two reads of the due (`QuietKept::stands`).
        #[cfg(any(feature = "listen", feature = "group"))]
        #[test]
        fn a_step_with_no_seat_answers_no_due_a_turn_moved() {
            a_step_beside_a_turn_answers_no_due_that_is_over(|quiet, marked| {
                let due_us = kept(quiet)?;
                (marked.load(Ordering::Acquire) == 0 && quiet.stands(due_us)).then_some(due_us)
            });
        }

        /// CONTROL of the test above: a step that reads the kept due once answers it after the turn
        /// took the mark.
        #[cfg(any(feature = "listen", feature = "group"))]
        #[test]
        #[should_panic(expected = "a due that is over")]
        fn a_step_that_reads_the_kept_due_once_answers_one_that_is_over() {
            a_step_beside_a_turn_answers_no_due_that_is_over(|quiet, marked| {
                let due_us = kept(quiet)?;
                (marked.load(Ordering::Acquire) == 0).then_some(due_us)
            });
        }

        /// Two threads: a send holds a face's place on one while the other, as a holder of the
        /// session's lock would, lets the link go, waiting for nothing, and finds the place held;
        /// the next placing then waits for the send, takes the place once it let go and puts the
        /// next parts in, which the next send writes on, the last parts written only while the send
        /// held them. Turned red by a let go that waits for the send or that the send's let go does
        /// not make (`FaceSite::empty_or_next`), or a send after the let go that reaches the last
        /// parts.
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
                        let mut send = site.hold_send().expect("the place holds parts");
                        taken.unpark();
                        done.park();
                        if let Some(tx) = send.tx() {
                            tx.fetch_add(1, Ordering::SeqCst);
                        }
                    });
                    taken.park();
                    site.empty_or_next();
                    assert_eq!(
                        site.try_lend(|_| ()),
                        Lend::Held,
                        "the place held by the send, found so with no wait"
                    );
                    done.unpark();
                    site.hold_for_placing().fill(move || next);
                });
                assert_eq!(
                    first.load(Ordering::SeqCst),
                    1,
                    "the last parts written by the send that held them"
                );
                let mut send = site.hold_send().expect("the parts placed");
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

        /// A reader that sleeps on a parker, which its link's waker wakes.
        struct ParkedReader(Parker);

        impl alloc::task::Wake for ParkedReader {
            fn wake(self: alloc::sync::Arc<Self>) {
                self.0.unpark();
            }

            fn wake_by_ref(self: &alloc::sync::Arc<Self>) {
                self.0.unpark();
            }
        }

        /// A read that found its link's place held sleeps until the place's holder lets go, and
        /// its holder's let go wakes it, whether the read's tell was left before the reader went to
        /// sleep or while it slept: the reader parks on a parker only the link's waker unparks, and
        /// the search reaches every order of its park against the tell and the let go. Turned red
        /// by a tell its holder does not carry out (`NEXT_TELL` left out of `NEXT_CARRIED`, or
        /// `carry_out` waking no reader for it): the reader then sleeps for good, and the search
        /// finds the run stuck.
        #[test]
        fn a_sleeping_reader_is_woken_as_the_place_it_told_is_let_go_of() {
            for tell_before_sleep in [true, false] {
                check(move || {
                    let reader = alloc::sync::Arc::new(ParkedReader(Parker::new()));
                    let site = FaceSite::<crate::sync::Shared, ReadParts>::empty();
                    let parts = ReadParts(
                        ApartWire {
                            holds: false,
                            owes: false,
                            finished: false,
                            aborted: Rc::new(Cell::new(0)),
                            ended: Ended::default(),
                            told: Ended::default(),
                        },
                        core::task::Waker::from(alloc::sync::Arc::clone(&reader)),
                        Ended::default(),
                    );
                    assert!(site.hold(parts).is_none());
                    let send = site.hold_send().expect("the place holds parts");
                    let sleeps = Parker::new();
                    scope(|threads| {
                        let (reader, sleeps) = (&reader, &sleeps);
                        threads.spawn(move || {
                            sleeps.unpark();
                            reader.0.park();
                        });
                        if tell_before_sleep {
                            site.tell_reader_or_next();
                            sleeps.park();
                        } else {
                            sleeps.park();
                            site.tell_reader_or_next();
                        }
                        drop(send);
                    });
                });
            }
        }

        /// A read that meets a send on its link holds the face's place for no instant, in every order
        /// of its tell and the send's let go: a send that tries the place after, as an operation
        /// under the send lock tries it, finds it free. Turned red by a tell that takes a free place
        /// to wake its reader (`FaceSite::read_wrote` through `FaceSite::leave`): the try finds it
        /// held, and what it had to write is lost.
        #[cfg(wz_link_owes)]
        #[test]
        fn a_read_that_tells_a_send_never_holds_the_place_itself() {
            check(|| {
                let reader = alloc::sync::Arc::new(ParkedReader(Parker::new()));
                let site = FaceSite::<crate::sync::Shared, ReadParts>::empty();
                let parts = ReadParts(
                    ApartWire {
                        holds: false,
                        owes: false,
                        finished: false,
                        aborted: Rc::new(Cell::new(0)),
                        ended: Ended::default(),
                        told: Ended::default(),
                    },
                    core::task::Waker::from(reader),
                    Ended::default(),
                );
                assert!(site.hold(parts).is_none());
                scope(|threads| {
                    threads.spawn(|| {
                        let link = Sending {
                            sending: Rc::new(Cell::new(true)),
                        };
                        let mark = site.facts().write_mark();
                        site.read_wrote(mark, &link, &mut ReadFacts::default());
                    });
                    drop(site.hold_send().expect("the place holds parts"));
                    let tried = site.try_hold_send();
                    assert!(
                        matches!(tried, Lend::Lent(_)),
                        "a send that tries the place finds the read there"
                    );
                });
            });
        }

        /// A placing that finds the face's place held while it holds no parts, by a send that
        /// finds none there, sleeps until that holder lets go, which wakes it through the reader
        /// the place kept as its last parts went: the search reaches every order of the send's
        /// take and let go against the placing's try, its tell and its sleep. Turned red by a place
        /// that keeps no reader as its parts go (`FaceSite::parts_go`), or a tell on an empty place
        /// that wakes none (`FaceSite::carry_out`): the reader then sleeps for good, and the search
        /// finds the run stuck.
        #[test]
        fn a_placing_that_finds_the_empty_place_held_is_woken_as_it_is_let_go_of() {
            check(|| {
                let reader = alloc::sync::Arc::new(ParkedReader(Parker::new()));
                let site = FaceSite::<crate::sync::Shared, ReadParts>::empty();
                let parts = ReadParts(
                    ApartWire {
                        holds: false,
                        owes: false,
                        finished: false,
                        aborted: Rc::new(Cell::new(0)),
                        ended: Ended::default(),
                        told: Ended::default(),
                    },
                    core::task::Waker::from(alloc::sync::Arc::clone(&reader)),
                    Ended::default(),
                );
                assert!(site.hold(parts).is_none());
                drop(site.take());
                scope(|threads| {
                    threads.spawn(|| {
                        assert!(site.hold_send().is_none(), "the place holds no parts");
                    });
                    match site.try_hold_for_placing() {
                        Some(placing) => drop(placing),
                        None => {
                            site.tell_reader_or_next();
                            reader.0.park();
                        }
                    }
                });
            });
        }

        /// Two threads: a send holds a face's place on one while the read, on the other, lets the
        /// link go, finds the place held and ends the link's wait, as a read that dials again does
        /// (its pump goes before the next link is placed); the send makes the let go as it lets go.
        /// Turned red by a holder that writes the read's facts as it lets the parts go
        /// (`FaceSite::carry_out`): where its write meets the read's, two tell the facts at once
        /// (`SiteFacts::one_teller`).
        #[test]
        fn a_send_that_lets_a_link_go_tells_nothing_beside_the_read() {
            check(|| {
                let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
                let site = FaceSite::<crate::sync::Shared, ApartParts>::empty();
                assert!(site.hold(held_parts(&aborted, &ended)).is_none());
                let taken = Parker::new();
                scope(|threads| {
                    threads.spawn(|| {
                        let send = site.hold_send().expect("the place holds parts");
                        taken.unpark();
                        drop(send);
                    });
                    taken.park();
                    site.empty_or_next();
                    site.facts().end_wait();
                });
                assert!(!holds_parts(&site), "the parts let go of");
                assert!(!site.holds_next(), "and nothing left to make");
                assert!(site.facts().wait().is_none(), "no wait names the link");
            });
        }

        /// A close left while another thread lets go of the face's place is told once, whichever of
        /// the two finds it, and none is left to make. Turned red by a release that frees the
        /// place past a note left to it (`PlaceHold::let_go_noted`), or a leave that notes a free
        /// place, after which neither makes the close.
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

        /// A close and then a let go of the link, left one after the other while another thread lets go
        /// of the face's place, are both made, whichever thread finds each: the second may be left
        /// while the first is being made, inside the hold taken to make it. Turned red by a hold
        /// taken to make a change that lets go past another (`FaceSite::leave` letting go without
        /// `FaceSite::let_go`), after which the link stays in the place until its next holder.
        #[test]
        fn a_change_left_while_another_is_made_is_made_as_well() {
            // The second change is left between the first one's making and the let go of the hold it
            // is made in: the thread that makes it is switched from twice, its leaver once.
            let search = Search {
                preemptions: 3,
                ..Search::default()
            };
            check_with(search, || {
                let (aborted, ended) = (Rc::new(Cell::new(0)), Ended::default());
                let site = FaceSite::<crate::sync::Shared, ApartParts>::empty();
                assert!(site.hold(held_parts(&aborted, &ended)).is_none());
                scope(|threads| {
                    threads.spawn(|| {
                        site.close_or_next();
                        site.empty_or_next();
                    });
                    // Lent where the let go is not made yet, and empty after it.
                    let _ = site.lend(|_| ());
                });
                assert_eq!(ended.load(Ordering::SeqCst), 1, "the close told once");
                assert!(!site.holds_next(), "and nothing left to make");
                assert!(!holds_parts(&site), "the parts let go of");
            });
        }

        /// Two threads writing one link, both leaving writes owed and one draining after, as a
        /// send under the place and the read's step outside it do, lose no count, and end owing a
        /// write exactly when the last drain began before the last write left owed. Turned red by a
        /// count of the writes moved by a load and a store (a lost write), or a drain that stores
        /// what it reads as it ends.
        #[cfg(wz_link_owes)]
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
        /// later lend. Turned red by a close not made (`FaceSite::carry_out`), made twice, or one told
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
                    faces.end_faces(&mut ());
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
