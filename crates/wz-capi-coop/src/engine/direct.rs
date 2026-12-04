// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read of a session that steps each face's link session itself, the dial role's and, with
//! `listen`, each a port gave or an attach dialled, then, with `group`, each group's session,
//! and hands each record out as it is read: a build without `threads`, and with `threads` one
//! whose form gives each value a lock of its own (`build.rs`). A connection a port holds is taken
//! by the read with no face's slot held, and its face's place is taken before the session's lock
//! (`CoopEngine::accept_links`). A group's session lies in the read slot of its place's row,
//! built there by the holder of that slot from what the group's join owed the row, and stepped
//! where it lies, with other threads under the session's lock but while a record it read is
//! handed out (`CoopEngine::row_turn`).
//!
//! The link's session lies in the engine's face ([`DirectFace`]), apart from the session's state,
//! in two parts as a send and a receive use it: the receive (the pump, what its steps are handed,
//! and the Router its fragments are staged in) behind the lock the read holds while it steps the
//! pump, and the send (the link's wire) in a place of its own that every send takes, whatever its
//! thread. Each record the pump reads is dispatched under the session's lock, which is then let
//! go of, and handed out to its callback before the next record is read. A callback so finds the
//! session free and what the records before its own did, may send on the session while the link
//! lends the frame it reads, and reads nothing when it reads the session: the face is held. A send
//! never waits for a read's step, nor for a callback inside it: the step does not hold the send's
//! place. A close from a callback ends the link's life and asks its
//! session to end; the pump goes once the read that steps it has returned from it.
//!
//! With `threads` the read task makes this read beside the program's calls, and a face's send place
//! is a lock of its own (`DirectLock`): a send on any thread waits for another send on the face,
//! never for the read. Its holder may then wait for the session's lock, so a look at a face's life,
//! which holds that lock, changes the face's place only by a try, and a change the try finds held
//! is owed to the read, which carries it out once the lock is let go of
//! (`SiteDebt::pay`).
//!
//! Where the read takes faces past the dial role's, an operation holds the send place of every
//! face before the session's lock, and a publish each face's place alone for that face's leg, so a
//! send to one face waits behind no send on another (`wz_face_places`, `build.rs`: named by
//! `face-send-places`, and every build with `threads`). A build of one thread without it has one
//! send place for every face, the session's lock (`wz_one_send_place`), as zenoh-pico has one
//! transmit lock for all its peers: an operation runs under that lock in its caller, a publish is
//! one leg that reaches every face, and each send lends its face's link by a try of the face's
//! place, which no other holder has while the one thread holds the session.
//!
//! Where the link stands is the life of the face's record ([`UnicastLink`]), the session's one
//! record of it, as in a build whose links are tasks: the engine's face holds what the life's
//! effects are carried out with (the dial under way, the link it made, the pump) and nothing of
//! where the link stands.

use super::*;

use core::marker::PhantomData;
#[cfg(any(wz_face_places, not(any(feature = "listen", feature = "group"))))]
use core::mem::ManuallyDrop;
use core::mem::MaybeUninit;
use core::ops::ControlFlow;
use core::ptr::addr_of_mut;
use core::sync::atomic::AtomicBool;

use crate::form::{lock_ranked, try_lock_ranked, RankedGuard};

#[cfg(wz_plans)]
use super::plan::{self, Draft, OnFull, Plan, PlanSlot};
#[cfg(all(wz_plans, feature = "tx-probe"))]
use wz_session_core::session_actions::RoomAsk;
#[cfg(wz_plans)]
use wz_session_core::session_tables::DeclaredRow;

#[cfg(any(feature = "resource-snapshot", feature = "link-facts"))]
use wz_runtime_coop::faces::MessageCount;
#[cfg(any(
    wz_face_places,
    wz_transmit_hold,
    feature = "group",
    not(feature = "listen")
))]
use wz_runtime_coop::faces::SiteSend;
use wz_runtime_coop::faces::{
    Dial, FaceAt, FaceSite, LinkEnd, ReadFacts, SendParts, WireParts, WriteMark,
};
use wz_runtime_coop::link_cells::{FaceHeld, FaceParts};
use wz_runtime_coop::pump_rows::PumpRows;
#[cfg(any(feature = "listen", feature = "group"))]
use wz_runtime_coop::pump_rows::RowMarks;
use wz_runtime_coop::session_runtime::CoopActions;
use wz_runtime_coop::session_runtime::RowCell;
#[cfg(not(feature = "threads"))]
use wz_runtime_coop::sync::ConfinedOwner;
use wz_runtime_coop::transport::{LinkOf, LinkPump, OpenedAs, PlacedWire, PumpPlace};
use wz_session_core::drive::LentDatagram;
use wz_session_core::driver_loop::DriverLoopOutcome;
use wz_session_core::driver_loop::{InPlaceRecord, RecordKind};
use wz_session_core::face_read::FaceDue;
#[cfg(feature = "group")]
use wz_session_core::face_read::HandSink;
#[cfg(any(feature = "listen", feature = "group"))]
use wz_session_core::face_read::{FaceMarks, RowKind};
use wz_session_core::face_read::{FaceRead, FaceRx, ReadInput, RecordHand, Walked};
#[cfg(any(feature = "listen", feature = "group"))]
use wz_session_core::link_life::LinkPhase;
use wz_session_core::link_life::{FaceIo, LinkInput, Refused, SessionEnded};
use wz_session_core::row_link::{RowGate, RowPlace};

#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
use wz_session_core::bounded::BoundedVec;
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
use wz_session_core::bounded::Static;

// The rows of the faces' table where the session's tables take their memory on use, each face made
// at its place's first face or its group's join.
#[cfg(all(any(feature = "listen", feature = "group"), wz_on_use))]
use wz_runtime_coop::once_rows::OnceRows;
#[cfg(feature = "group")]
use wz_session_core::response_sink::FaceSink;
use wz_session_core::response_sink::{DeclareReplySink, LivelinessGetPrune, ResponseSink};

/// The pump of the session's one link, which the read steps itself, reading the link as the type
/// the stack's links are (`LinkOf`): where their set is closed, with no table.
type DirectPump<L, C> = LinkPump<Face<C, L>, LinkOf<Face<C, L>>>;

/// What the read and the link's end share of the link's session: whether its pump ended, and
/// whether the session asked it to end. Read and written with loads and stores: the pump's end is
/// read by the read that steps it, and the session asks while the read may hold the pump.
#[derive(Default)]
pub(super) struct EndFlags {
    ended: AtomicBool,
    asked: AtomicBool,
}

impl EndFlags {
    /// A link whose session neither ended nor was asked to.
    fn ready(&self) {
        self.ended.store(false, Ordering::Release);
        self.asked.store(false, Ordering::Release);
    }

    /// Whether the link's session ended, or was asked to.
    fn over(&self) -> bool {
        self.ended.load(Ordering::Acquire) || self.asked.load(Ordering::Acquire)
    }
}

/// How the session of the one link the read steps itself ends ([`LinkEnd`]): as the read's last
/// step of the pump said, and, asked by the session, once the read has returned from the pump.
pub(crate) struct DirectEnd {
    flags: NonNull<EndFlags>,
}

impl DirectEnd {
    /// Whether this is the end of the face whose flags are `flags`: each face's flags lie in the
    /// face, so they name it.
    #[cfg(wz_face_places)]
    pub(super) fn is_of(&self, flags: &EndFlags) -> bool {
        core::ptr::eq(self.flags(), flags)
    }

    /// The flags the end reads and writes.
    fn flags(&self) -> &EndFlags {
        // SAFETY: the flags are a field of one of the engine's faces, each of which lies in its
        // row of the faces' table (`FaceSlots`) from the engine's making to its drop. A wire,
        // which holds this end, is reached only through the engine's state: by the engine's drop
        // before its fields go, and not after, as an end does nothing in its own drop.
        unsafe { self.flags.as_ref() }
    }
}

impl LinkEnd for DirectEnd {
    fn finished(&self) -> bool {
        self.flags().ended.load(Ordering::Acquire)
    }

    fn abort(&self) {
        self.flags().asked.store(true, Ordering::Release);
    }
}

/// What the records a read hands out of a face are answered through, beside the session's
/// tables, as the read lends them: a link's actions, which answer its one peer, or a group's
/// replies, which answer its members on the group's stage, or, in a build that joins groups, the
/// one of the two the face is (`FaceSink`), so the dispatch of every face's records is one body
/// and the face's kind is read where an answer is written.
pub(crate) trait RecordActions:
    ResponseSink + DeclareReplySink + LivelinessGetPrune
{
    /// What the dispatch of the face's records stages its replies and its answers on.
    type Sink: ResponseSink + DeclareReplySink + LivelinessGetPrune;

    /// The sink the face's records are answered through.
    fn sink(&self) -> &Self::Sink;

    /// Whether the face drops a peer's Interest unread, in a build whose session core answers
    /// Interests (`wz_interest_answer`, which another crate of the graph can turn on): a link,
    /// where the session's links answer none (`links_answer` false: a build without this crate's
    /// `interest-answer`, or the session's policy of that name off), as zenoh-pico's unicast
    /// session answers none.
    #[cfg(wz_interest_answer)]
    fn drops_interests(&self, links_answer: bool) -> bool;

    /// The peer the face's records come from, as a declaration watch hears it.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    fn record_peer(&self) -> Option<wz_session_core::session_zid::SessionZid>;

    /// Keep the key form of each query `event` carries by an id of the shared dictionary, so a
    /// reply on its key mirrors it.
    #[cfg(all(feature = "queryable", feature = "shared-key-ids"))]
    fn keep_request_keys(&self, event: &IterationEvent<'_, '_>);

    /// Whether a Final the face's records owe stays in its query's row, to be sent once nothing of
    /// the session is held (`CoopEngine::send_finals_owed`): a link's, whose room a send under
    /// the session's lock may not wait for. A group's stage is written as its records are read.
    #[cfg(wz_finals_kept)]
    fn keeps_finals(&self) -> bool;
}

/// A link's records are answered by its session's actions, to its one peer.
impl<C: ClockSource + 'static, D: ?Sized + DynSink> RecordActions for &LinkActions<C, D> {
    type Sink = LinkActions<C, D>;

    #[inline(always)]
    fn sink(&self) -> &Self::Sink {
        self
    }

    #[cfg(wz_interest_answer)]
    #[inline(always)]
    fn drops_interests(&self, links_answer: bool) -> bool {
        !links_answer
    }

    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    fn record_peer(&self) -> Option<wz_session_core::session_zid::SessionZid> {
        self.peer_session_zid()
    }

    #[cfg(all(feature = "queryable", feature = "shared-key-ids"))]
    fn keep_request_keys(&self, event: &IterationEvent<'_, '_>) {
        self.note_requests(event);
    }

    #[cfg(wz_finals_kept)]
    fn keeps_finals(&self) -> bool {
        true
    }
}

/// A group's records are answered on the group's stage, to its members, none of which is the
/// one peer a declaration watch is told of, and none of which names a key by the shared
/// dictionary a reply mirrors.
#[cfg(feature = "group")]
impl<K, C, G> RecordActions for &super::group::GroupReplies<K, C, G>
where
    K: ?Sized + wz_runtime_coop::session_drive::DynSink,
    C: ClockSource + 'static,
    G: wz_runtime_coop::group_transport::SplitGroup + 'static,
{
    type Sink = super::group::GroupReplies<K, C, G>;

    #[inline(always)]
    fn sink(&self) -> &Self::Sink {
        self
    }

    #[cfg(wz_interest_answer)]
    #[inline(always)]
    fn drops_interests(&self, _links_answer: bool) -> bool {
        false
    }

    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    fn record_peer(&self) -> Option<wz_session_core::session_zid::SessionZid> {
        None
    }

    #[cfg(all(feature = "queryable", feature = "shared-key-ids"))]
    fn keep_request_keys(&self, _event: &IterationEvent<'_, '_>) {}

    #[cfg(wz_finals_kept)]
    fn keeps_finals(&self) -> bool {
        false
    }
}

/// The records of a face of either kind are answered as the kind the face is.
#[cfg(feature = "group")]
impl<A: RecordActions, G: RecordActions> RecordActions for FaceSink<A, G> {
    type Sink = Self;

    #[inline(always)]
    fn sink(&self) -> &Self {
        self
    }

    #[cfg(wz_interest_answer)]
    fn drops_interests(&self, links_answer: bool) -> bool {
        match self {
            FaceSink::Link(link) => link.drops_interests(links_answer),
            FaceSink::Group(group) => group.drops_interests(links_answer),
        }
    }

    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    fn record_peer(&self) -> Option<wz_session_core::session_zid::SessionZid> {
        match self {
            FaceSink::Link(link) => link.record_peer(),
            FaceSink::Group(group) => group.record_peer(),
        }
    }

    #[cfg(all(feature = "queryable", feature = "shared-key-ids"))]
    fn keep_request_keys(&self, event: &IterationEvent<'_, '_>) {
        match self {
            FaceSink::Link(link) => link.keep_request_keys(event),
            FaceSink::Group(group) => group.keep_request_keys(event),
        }
    }

    #[cfg(wz_finals_kept)]
    fn keeps_finals(&self) -> bool {
        match self {
            FaceSink::Link(link) => link.keeps_finals(),
            FaceSink::Group(group) => group.keeps_finals(),
        }
    }
}

/// What a read answers the records of a face through: a link's actions in a build that joins no
/// group, and either kind of face's in one that does, one type for both, so the read's sink and
/// every dispatch under it are one body.
#[cfg(not(feature = "group"))]
type FaceAnswer<'a, L, C> = &'a LinkActions<C, SinkOf<L>>;
#[cfg(feature = "group")]
type FaceAnswer<'a, L, C> = FaceSink<
    &'a LinkActions<C, SinkOf<L>>,
    &'a super::group::GroupReplies<SinkOf<L>, C, GroupOf<L>>,
>;

/// What the read hands each step of a face's pump with, beside the engine: the face the pump
/// serves, what its records are answered through (a link's actions, a group's replies), and the
/// session's planes the dispatch of a record writes ([`FaceDispatch`] in a build whose links run
/// as tasks).
pub(crate) struct FaceRecords<A> {
    pub(super) face: HeldFace,
    pub(super) actions: A,
    #[cfg(feature = "queryable")]
    pub(super) plane: PlacedRef<QueryPlane>,
    /// The face's generation, which the queries it carries are answered under.
    #[cfg(feature = "queryable")]
    pub(super) generation: u64,
    /// Whether Pushes were dispatched whose drains are still owed ([`RecordHand::end_records`]).
    pub(super) after_pushes: bool,
    /// The engine's count of the changes the faces' kept Interests reconcile with, as it stood when
    /// this face last settled (`CoopEngine::owe_settles`).
    #[cfg(wz_interest_future)]
    pub(super) settled: u32,
}

/// The records of a link, answered by its session's actions.
pub(super) type LinkRecords<C, D> = FaceRecords<LinkHandle<C, D>>;

// Written for the handle's own type rather than `LinkRecords<C, D>`, as `RecordActions`'s impl for a
// link's actions is: the alias's handle is a projection, out of which an impl's header cannot
// read `C`.
impl<C: ClockSource + 'static, D: ?Sized + DynSink> FaceRecords<CoopActions<LinkActions<C, D>>> {
    /// What the link whose records these are says of its peer once its handshake completed
    /// (`UpFacts`), read off the records' own handle on the link's actions.
    fn up_facts(&self) -> UpFacts {
        let facts = UpFacts::of_actions(&*self.actions);
        #[cfg(feature = "queryable")]
        {
            facts.under(self.generation)
        }
        #[cfg(not(feature = "queryable"))]
        {
            facts
        }
    }
}

impl<A> FaceRecords<A> {
    /// The records as a step of the face's read lends them to its sink, answered through what
    /// `answer` reads the face's actions as: the read's one answer type, whatever the face's kind.
    fn lend<'a, X>(&'a mut self, answer: impl FnOnce(&'a A) -> X) -> RecordsLent<'a, X> {
        let Self {
            face,
            actions,
            #[cfg(feature = "queryable")]
            plane,
            #[cfg(feature = "queryable")]
            generation,
            after_pushes,
            #[cfg(wz_interest_future)]
            settled,
        } = self;
        RecordsLent {
            face: *face,
            answer: answer(actions),
            #[cfg(feature = "queryable")]
            plane,
            #[cfg(feature = "queryable")]
            generation: *generation,
            after_pushes,
            #[cfg(wz_interest_future)]
            settled,
        }
    }
}

/// A face's records as a step of its read lends them to the read's sink: the face, what its
/// records are answered through (`X`, the read's one answer type), the planes the dispatch of a
/// record writes, and the mark of the drains its Pushes put off, which outlives the step.
pub(super) struct RecordsLent<'a, X> {
    pub(super) face: HeldFace,
    pub(super) answer: X,
    #[cfg(feature = "queryable")]
    plane: &'a PlacedRef<QueryPlane>,
    /// The face's generation, which the queries it carries are answered under.
    #[cfg(feature = "queryable")]
    pub(super) generation: u64,
    /// Whether Pushes were dispatched whose drains are still owed ([`RecordHand::end_records`]).
    after_pushes: &'a mut bool,
    /// The face's count at its last settle (`FaceRecords::settled`), which outlives the step.
    #[cfg(wz_interest_future)]
    settled: &'a mut u32,
}

impl<X: RecordActions> RecordsLent<'_, X> {
    /// Dispatch `event`, an event of the face that is no record (a verdict of the link, an empty
    /// frame), to the face's tables `hand` reaches, the held session's, and send what it staged.
    #[cfg(feature = "queryable")]
    fn dispatch<Rec: 'static>(&self, hand: &mut Dispatch<'_, Rec>, event: IterationEvent<'_, '_>) {
        let face = self.face;
        // What the declaration watches are told of this frame is this face's peer's.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        hand.hear_decl_link(|| self.answer.record_peer());
        hand.dispatch_event(face, event);
        hand.flush_pending_replies(face, self.answer.sink());
        self.end_arrivals();
    }

    /// Dispatch `record`, a record that is not a Push lent where its frame lies, to the planes its
    /// kind names of the face's tables `hand` reaches, the held session's, and send what it
    /// staged.
    #[cfg(feature = "queryable")]
    fn dispatch_record<Rec: 'static>(
        &self,
        hand: &mut Dispatch<'_, Rec>,
        record: &InPlaceRecord<'_, '_>,
    ) {
        let face = self.face;
        // What the declaration watches are told of this record is this face's peer's.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        hand.hear_decl_link(|| self.answer.record_peer());
        hand.dispatch_record(face, record);
        hand.flush_pending_replies(face, self.answer.sink());
        self.end_arrivals();
    }

    /// Whether the face drops `record` unread: a peer's Interest, where the face drops them
    /// (`RecordActions::drops_interests`, `links_answer` whether the session's links answer),
    /// stages nothing for it.
    #[inline(always)]
    fn drops(&self, record: &InPlaceRecord<'_, '_>, links_answer: bool) -> bool {
        #[cfg(wz_interest_answer)]
        {
            self.answer.drops_interests(links_answer) && record.kind() == RecordKind::Interest
        }
        #[cfg(not(wz_interest_answer))]
        {
            let _ = (record, links_answer);
            false
        }
    }

    /// Let go of the queries of the face whose Finals its dispatch owes, the replies it staged sent
    /// already, each Final whose query nothing else holds sent now (`QueryPlane::end_arrivals`),
    /// or, on a link, left in its row to be sent once the session's lock is let go of
    /// (`QueryPlane::end_arrivals_unsent`): a send under that lock may not wait for room.
    #[cfg(feature = "queryable")]
    pub(super) fn end_arrivals(&self) {
        #[cfg(wz_finals_kept)]
        if self.answer.keeps_finals() {
            let _ = self.plane.end_arrivals_unsent(self.generation);
            return;
        }
        let sink = self.answer.sink();
        self.plane.end_arrivals(self.generation, |rid, qos| {
            sink.send_response_final(rid, qos)
        });
    }

    /// The walk of the query `rid` of the face owes its `Final`, of `qos`, and lets go of it: sent
    /// now when nothing holds the query, and otherwise once the last callback or kept query holding
    /// it lets go. On a link a Final due now stays in its row, to be sent once the session's lock
    /// is let go of, as [`Self::end_arrivals`] leaves one.
    #[cfg(feature = "queryable")]
    pub(super) fn owe_final(&self, rid: wz_session_core::wire_id::RequestId, qos: QosLevel) {
        let generation = self.generation;
        #[cfg(wz_finals_kept)]
        if self.answer.keeps_finals() {
            let (due, kept) = self.plane.with_holds(|holds| {
                holds.keeping_finals(|holds| {
                    let due = holds.end_owing(generation, rid, qos);
                    (
                        due,
                        due.is_some() && holds.final_left(generation, rid, false),
                    )
                })
            });
            if kept {
                self.plane.note_unsent();
            } else if let Some(qos) = due {
                // A query that holds no row is answered at once, as it always was.
                self.answer.sink().send_response_final(rid, qos);
            }
            return;
        }
        if let Some(qos) = self
            .plane
            .with_holds(|holds| holds.end_owing(generation, rid, qos))
        {
            self.answer.sink().send_response_final(rid, qos);
        }
    }

    /// Keep the key form of each query `event` carries by an id of the shared dictionary, so a
    /// reply on its key mirrors it.
    #[cfg(all(feature = "queryable", feature = "shared-key-ids"))]
    pub(super) fn note_requests(&self, event: &IterationEvent<'_, '_>) {
        self.answer.keep_request_keys(event);
    }

    /// A build without the shared key ids keeps no key form of a query.
    #[cfg(all(feature = "queryable", not(feature = "shared-key-ids")))]
    pub(super) fn note_requests(&self, _event: &IterationEvent<'_, '_>) {}

    /// See the build with queryables: one without has no query to owe a Final.
    #[cfg(not(feature = "queryable"))]
    fn dispatch<Rec: 'static>(&self, hand: &mut Dispatch<'_, Rec>, event: IterationEvent<'_, '_>) {
        // What the declaration watches are told of this frame is this face's peer's.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        hand.hear_decl_link(|| self.answer.record_peer());
        hand.dispatch_to(self.face, event, self.answer.sink());
    }

    /// See the build with queryables: one without has no query to owe a Final.
    #[cfg(not(feature = "queryable"))]
    fn dispatch_record<Rec: 'static>(
        &self,
        hand: &mut Dispatch<'_, Rec>,
        record: &InPlaceRecord<'_, '_>,
    ) {
        // What the declaration watches are told of this record is this face's peer's.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        hand.hear_decl_link(|| self.answer.record_peer());
        hand.dispatch_record(self.face, record);
        hand.drain_after(self.face, self.answer.sink());
    }
}

/// Whether `event` is one a face's records hand nothing for (`DirectSink::hand`): a verdict of the
/// link's own timers (its lease, its keep-alive) and a unit that only stamped the lease (a peer's
/// keep-alive), which carry no record, and the member a group's walk names ahead of each
/// datagram's records, which none of the session's planes reads. Dispatched, each would count as a
/// write of the peers' tables (`MatchingRead::wrote`) and owe the session's bookkeeping at the
/// face's next look, for every datagram of a stream of samples.
fn passed_over(event: &IterationEvent<'_, '_>) -> bool {
    matches!(
        event,
        IterationEvent::Lease(_)
            | IterationEvent::KeepAlive(_)
            | IterationEvent::Poll(DriverLoopOutcome::SideEffectOnly)
            | IterationEvent::MulticastSource(_)
    )
}

/// What a step of a face's read hands the face's records to, whatever the face's kind: each
/// dispatched under the session's lock, which is let go of before the record is handed out, so its
/// callback finds the session free and the next record is read after the callback returned. One
/// type for a link's records and a group's, so the walk that hands them is one body for both.
struct DirectSink<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
    engine: &'a CoopEngine<L, C>,
    records: RecordsLent<'a, FaceAnswer<'a, L, C>>,
    /// A group's: what each of its events is noted against before it is handed out, and the
    /// session's lock its step is made under. A link's records have none.
    #[cfg(feature = "group")]
    group: Option<GroupHold<'a, L, C>>,
}

/// What the sink of a group's records holds beside a face's: the group's notes, which each event
/// is noted against before it is dispatched (its members, the asks of its members), and, where
/// other threads reach the session, the session's lock the group's step is made under, let go of
/// while each event is dispatched and taken again after it.
#[cfg(feature = "group")]
struct GroupHold<'a, L: CoopLinks + 'static, C: ClockSource + 'static> {
    notes: super::group::GroupNotes<'a, SinkOf<L>, C, GroupOf<L>>,
    #[cfg(feature = "threads")]
    held: Option<super::CoreGuard<'a, L, C>>,
}

impl<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static> DirectSink<'a, L, C> {
    /// The sink of the records of the link `records` holds, which a step of its pump hands out.
    fn link(engine: &'a CoopEngine<L, C>, records: &'a mut LinkRecords<C, SinkOf<L>>) -> Self {
        #[cfg(not(feature = "group"))]
        let records = records.lend(|actions| &**actions);
        #[cfg(feature = "group")]
        let records = records.lend(|actions| FaceSink::Link(&**actions));
        Self {
            engine,
            records,
            #[cfg(feature = "group")]
            group: None,
        }
    }

    /// The sink of the records of a group's session, `records`, each event noted against the
    /// group's `notes` before it is handed out: made where the step of the group's session is made,
    /// under the session's lock where other threads reach the session, which the sink holds.
    #[cfg(feature = "group")]
    fn group(
        engine: &'a CoopEngine<L, C>,
        records: &'a mut super::group::GroupRecords<SinkOf<L>, C, GroupOf<L>>,
        notes: super::group::GroupNotes<'a, SinkOf<L>, C, GroupOf<L>>,
    ) -> Self {
        Self {
            engine,
            records: records.lend(FaceSink::Group),
            group: Some(GroupHold {
                notes,
                #[cfg(feature = "threads")]
                held: Some(engine.core.lock()),
            }),
        }
    }

    /// Let go of the session's lock a group's step is made under: whether it was held.
    #[cfg(all(feature = "group", feature = "threads"))]
    fn let_go(&mut self) -> bool {
        let guard = self.group.as_mut().and_then(|group| group.held.take());
        let held = guard.is_some();
        drop(guard);
        held
    }

    /// Take the session's lock again where `held`, as [`Self::let_go`] found it.
    #[cfg(all(feature = "group", feature = "threads"))]
    fn hold_again(&mut self, held: bool) {
        if let Some(group) = self.group.as_mut().filter(|_| held) {
            group.held = Some(self.engine.core.lock());
        }
    }

    /// The end of a run of Pushes: at the end of the frame, or before the first record of it that
    /// is not a Push (`within_frame`), which a test counts as a build whose links are tasks does
    /// (`FaceDispatch`). A Push stages nothing for its face's peer and a callback sends what it
    /// sends in its own call, so the run owes the face a settle (`Dispatch::settle`) only where the
    /// application changed what the face's kept Interests reconcile with since the face last
    /// settled (`CoopEngine::owe_settles`), which is read with no lock: a run that owes none takes
    /// no lock after it, and the next put of another thread finds the session free of the read.
    /// What a settle leaves to hand out is the read's to hand out, once after every face and group
    /// it stepped (`CoopEngine::pump`), or the next record's of the frame.
    fn drain_pushes(&mut self, within_frame: bool) {
        if !core::mem::take(&mut *self.records.after_pushes) {
            return;
        }
        // Counted under a take of the lock no count of the session's takes sees: the test's own.
        #[cfg(all(test, feature = "std", feature = "queryable"))]
        if within_frame {
            self.engine
                .core
                .lock()
                .0
                .session
                .delivery
                .counts
                .count_drain_within_frame();
        }
        #[cfg(not(all(test, feature = "std", feature = "queryable")))]
        let _ = within_frame;
        #[cfg(wz_interest_future)]
        if let Some(owed) = self.engine.settle_owed_since(*self.records.settled) {
            let Some(mut held) = self.engine.live() else {
                return;
            };
            held.0
                .hand()
                .settle(self.records.face, self.records.answer.sink());
            *self.records.settled = owed;
        }
    }

    /// Whether the run of Pushes this sink handed owes its face a settle (`Self::drain_pushes`),
    /// read with no lock as the drain reads it.
    #[cfg(all(feature = "group", feature = "threads"))]
    fn owes_settle(&self) -> bool {
        #[cfg(wz_interest_future)]
        {
            *self.records.after_pushes
                && self
                    .engine
                    .settle_owed_since(*self.records.settled)
                    .is_some()
        }
        #[cfg(not(wz_interest_future))]
        {
            false
        }
    }

    /// Hand `event`, which lends no record of a frame ([`Self::hand_record`] hands each by its
    /// kind), out as the face's records are: dispatched under the session's lock, which no caller
    /// holds.
    #[inline(always)]
    fn hand(&mut self, event: IterationEvent<'_, '_>) {
        // A message dropped for want of a chain buffer is the session's count, which outlives the
        // face that dropped it.
        #[cfg(feature = "transport-stats")]
        if matches!(
            event,
            IterationEvent::ReassemblyDropped(
                wz_session_core::driver_loop::ReassemblyDropReason::PoolExhausted
            )
        ) {
            self.engine.reassembly_drops.fetch_add(1, Ordering::Relaxed);
        }
        // A verdict that ends the link, or an outcome of its loop that is no side effect, named
        // for a test that loses a link.
        #[cfg(all(
            test,
            feature = "std",
            feature = "listen",
            feature = "query",
            feature = "queryable",
            feature = "threads"
        ))]
        if matches!(
            event,
            IterationEvent::Lease(
                wz_session_core::lease::LeaseCheckOutcome::Expired
                    | wz_session_core::lease::LeaseCheckOutcome::DeclarationsStalled
            )
        ) || matches!(event, IterationEvent::Poll(outcome)
                if !matches!(outcome, DriverLoopOutcome::SideEffectOnly))
        {
            self.engine.takes.note_link_end(format_args!("{event:?}"));
        }
        #[cfg(test)]
        if matches!(
            event,
            IterationEvent::KeepAlive(wz_session_core::lease::KeepAliveCheckOutcome::Emitted)
        ) {
            self.engine
                .takes
                .keep_alives
                .fetch_add(1, Ordering::Relaxed);
        }
        if passed_over(&event) {
            return;
        }
        // What the Pushes before this event put off is done before it, as it was after each.
        self.drain_pushes(true);
        let Some(mut held) = self.engine.live() else {
            return;
        };
        self.engine
            .dispatch_records(&mut held, &self.records, event);
        // What the event owes the program is handed out with the session free: the hand-out takes
        // the session's lock again, a face's change among what it takes.
        drop(held);
        self.engine.deliver();
    }

    /// Hand `record`, a record of a frame lent where it lies, through the one entry its kind names
    /// (`Self::entry_of`), as zenoh-pico's dispatch switches on the record's tag once
    /// (`vendor/zenoh-pico/src/session/rx.c` @ `switch (msg->_tag) {`): the kind is read once, the
    /// entry reads the record as that kind alone and takes the session at most once for it, and
    /// what the session owes after it is handed out where the entry says so.
    #[inline(always)]
    fn hand_record(&mut self, record: InPlaceRecord<'_, '_>) {
        let kind = record.kind();
        // What the Pushes before this record put off is done before it, as it was after each. A
        // Push is one of the run and puts its own drain off.
        if kind != RecordKind::Push {
            self.drain_pushes(true);
        }
        #[cfg(test)]
        let before = self.engine.takes.core.load(Ordering::Relaxed);
        let handed = Self::entry_of(kind)(self, &record);
        #[cfg(test)]
        {
            let took = self
                .engine
                .takes
                .core
                .load(Ordering::Relaxed)
                .wrapping_sub(before);
            let takes = &self.engine.takes;
            takes.record_hands[kind as usize].fetch_add(1, Ordering::Relaxed);
            takes.record_holds[kind as usize].fetch_max(took, Ordering::Relaxed);
        }
        if handed == RecordHanded::Deliver {
            self.engine.deliver();
        }
    }

    /// The entry a record of `kind` is handed through, one for each kind, every kind named: a kind
    /// the build reads into no plane of its own is the general dispatch's (`Self::hand_control`),
    /// and one no plane reads at all is dropped unread (`Self::drop_record`).
    fn entry_of(kind: RecordKind) -> KindHand<'a, L, C> {
        match kind {
            RecordKind::Push => Self::hand_push,
            RecordKind::Request => Self::REQUEST,
            RecordKind::Response => Self::RESPONSE,
            RecordKind::ResponseFinal => Self::RESPONSE_FINAL,
            RecordKind::Declare => Self::DECLARE,
            RecordKind::Interest => Self::hand_interest,
            // A mesh's topology is the routing host's, which reads it beside the session.
            RecordKind::Oam => Self::drop_record,
        }
    }

    #[cfg(feature = "queryable")]
    const REQUEST: KindHand<'a, L, C> = Self::hand_request;
    #[cfg(not(feature = "queryable"))]
    const REQUEST: KindHand<'a, L, C> = Self::hand_control;
    #[cfg(feature = "query")]
    const RESPONSE: KindHand<'a, L, C> = Self::hand_response;
    #[cfg(not(feature = "query"))]
    const RESPONSE: KindHand<'a, L, C> = Self::hand_control;
    #[cfg(feature = "query")]
    const RESPONSE_FINAL: KindHand<'a, L, C> = Self::hand_response_final;
    #[cfg(not(feature = "query"))]
    const RESPONSE_FINAL: KindHand<'a, L, C> = Self::hand_control;
    #[cfg(feature = "liveliness")]
    const DECLARE: KindHand<'a, L, C> = Self::hand_declare;
    #[cfg(not(feature = "liveliness"))]
    const DECLARE: KindHand<'a, L, C> = Self::hand_control;

    /// A Push: handed to its subscribers one row at a time (`pinned`), none of it into the round.
    /// What its callbacks left to hand out is handed out with the drains of its run
    /// (`Self::drain_pushes`), once for the run rather than once a Push.
    fn hand_push(&mut self, record: &InPlaceRecord<'_, '_>) -> RecordHanded {
        self.engine.hand_lent_push(self.records.face, record);
        *self.records.after_pushes = true;
        RecordHanded::Done
    }

    /// A group's Push under `held`, the hold its step is made under (`Self::record`), as
    /// [`Self::hand_push`] hands one under a take of its own; counted as `Self::hand_record`
    /// counts each record, with no take of its own. A closed session hands nothing, as
    /// `CoopEngine::live` refuses it.
    #[cfg(all(feature = "group", feature = "threads"))]
    fn hand_push_held(&mut self, held: super::CoreGuard<'a, L, C>, record: &InPlaceRecord<'_, '_>) {
        #[cfg(test)]
        self.engine.takes.record_hands[RecordKind::Push as usize].fetch_add(1, Ordering::Relaxed);
        if self.engine.closed.load(Ordering::Acquire) {
            return;
        }
        self.engine
            .hand_lent_push_held(super::LiveCore::of(held), self.records.face, record);
        *self.records.after_pushes = true;
    }

    /// A Request: its query read under the session's lock and handed to each queryable it reaches
    /// with the lock let go of, its Final owed after (`queries`), none of it into the round. A
    /// Request no queryable is handed sends what its dispatch owes; one the lent form does not
    /// represent is handed by its owned projection.
    #[cfg(feature = "queryable")]
    fn hand_request(&mut self, record: &InPlaceRecord<'_, '_>) -> RecordHanded {
        let face = self.records.face;
        let mut room = wz_session_core::wireexpr_resolve::KeyexprBuf::new();
        let Some(mut held) = self.engine.live() else {
            return RecordHanded::Deliver;
        };
        // A query by an id of the shared dictionary is kept before any queryable is handed it,
        // so its replies mirror its key form.
        super::queries::QueryFace::keep_query_keys(
            &self.records,
            &IterationEvent::InPlace(*record),
        );
        let mut hand = held.0.hand();
        let pinned = hand.pin_request(
            face,
            record,
            &mut room,
            &mut self
                .engine
                .plane
                .arrivals(self.records.generation, self.records.face.at()),
        );
        match pinned {
            // SAFETY: what the query borrows outlives the walk, which holds it no longer than this
            // call: the frame is lent by the pump the read holds through it, `room` stays in this
            // frame, and the face's peer and its buffer are neither written nor let go of while it
            // runs (`queries`).
            Ok(Some(query)) => {
                let mut query = unsafe { super::queries::past_the_lock(query, record) };
                self.engine.hand_query(held, &self.records, &mut query);
            }
            Ok(None) => self.records.end_arrivals(),
            Err(wz_session_core::driver_loop::OwedToProjection) => {
                self.engine
                    .hand_projected_query(held, &self.records, record);
            }
        }
        RecordHanded::Deliver
    }

    /// A Response: its reply read under the session's lock and handed to the get it answers with
    /// the lock let go of (`replies`), none of it into the round; one the lent form does not
    /// represent is handed by its owned projection.
    #[cfg(feature = "query")]
    fn hand_response(&mut self, record: &InPlaceRecord<'_, '_>) -> RecordHanded {
        let face = self.records.face;
        let mut room = wz_session_core::reply::ReplyRoom::default();
        let Some(mut held) = self.engine.live() else {
            return RecordHanded::Deliver;
        };
        let mut hand = held.0.hand();
        let lent = hand.lend_reply(face, record, &mut room);
        match lent {
            // SAFETY: what the reply borrows outlives its delivery below: the frame is lent by
            // the pump the read holds through it, `room` stays in this frame, and the face's peer
            // is neither written nor let go of while it runs (`replies`).
            Ok(Some(reply)) => {
                let reply = unsafe { super::reply_past_the_read(reply, record) };
                self.engine.hand_reply(held, face, &reply);
            }
            Ok(None) => {}
            Err(wz_session_core::driver_loop::OwedToProjection) => {
                let projected = held.0.hand().project_reply(face, record);
                if let Some(reply) = projected {
                    self.engine.hand_reply(held, face, &reply);
                }
            }
        }
        RecordHanded::Deliver
    }

    /// A ResponseFinal, read by the pending gets alone. The leg it ends is the session's own ask
    /// and stages nothing for the face's peer, so it owes no drain (`Dispatch::settle`); the get
    /// it ends is handed out by the read's delivery.
    #[cfg(feature = "query")]
    fn hand_response_final(&mut self, record: &InPlaceRecord<'_, '_>) -> RecordHanded {
        if let Some(mut held) = self.engine.live() {
            held.0.hand().dispatch_reply(self.records.face, record);
            // The Final may have ended its get: the delivery after the read hands it out.
            self.engine.note_ended_gets(&held.0.session);
        }
        RecordHanded::Done
    }

    /// A Declare: an alive token answering a pending liveliness get is handed to that get as a
    /// reply is (`replies`); otherwise the declaration is dispatched under the session's lock and
    /// its peer token handed to each liveliness subscriber it reaches after it (`tokens`).
    #[cfg(feature = "liveliness")]
    fn hand_declare(&mut self, record: &InPlaceRecord<'_, '_>) -> RecordHanded {
        use super::registry::TokenLent;
        let face = self.records.face;
        #[cfg(feature = "liveliness-get")]
        let mut key = wz_session_core::wireexpr_resolve::KeyexprRow::new_static();
        let mut news = wz_session_core::declare::liveliness_subscriber::TokenNews::default();
        let Some(mut held) = self.engine.live() else {
            return RecordHanded::Deliver;
        };
        let lent = held.0.hand().lend_token(
            face,
            record,
            #[cfg(feature = "liveliness-get")]
            &mut key,
            &mut news,
        );
        match lent {
            #[cfg(feature = "liveliness-get")]
            TokenLent::Token(interest_id) => {
                let key = wz_session_core::wireexpr_resolve::KeyexprOut::as_str(&key);
                self.engine.hand_token(held, face, interest_id, key);
            }
            TokenLent::News => {
                self.engine
                    .tell_declaration(held, &self.records, record, Some(&news));
            }
            TokenLent::Nothing => {
                self.engine
                    .tell_declaration(held, &self.records, record, None);
            }
        }
        RecordHanded::Deliver
    }

    /// An Interest: a group member's answered on the group from the session's tables under the
    /// session's lock and handed to no plane (`Dispatch::answer_member`); a link's dropped unread,
    /// with the session not taken, by a face that answers none (`RecordActions::drops_interests`),
    /// and otherwise dispatched to the planes that answer it. A closed session answers nothing.
    fn hand_interest(&mut self, record: &InPlaceRecord<'_, '_>) -> RecordHanded {
        #[cfg(feature = "group")]
        if let Some(group) = &self.group {
            let (answering, replies) = group.notes.answering();
            if let Some(mut held) = self.engine.live() {
                held.0
                    .hand()
                    .answer_member(self.records.face, record, answering, &replies);
            }
            return RecordHanded::Done;
        }
        if self
            .records
            .drops(record, self.engine.answers_link_interests())
        {
            return RecordHanded::Done;
        }
        self.hand_control(record)
    }

    /// A record dispatched to the planes its kind names under the session's lock, and what that
    /// staged sent after it. A closed session hands nothing.
    fn hand_control(&mut self, record: &InPlaceRecord<'_, '_>) -> RecordHanded {
        let Some(mut held) = self.engine.live() else {
            return RecordHanded::Done;
        };
        self.engine
            .dispatch_record(&mut held, &self.records, record);
        RecordHanded::Deliver
    }

    /// A record no plane of the session reads: handed nowhere, the session not taken.
    fn drop_record(&mut self, _record: &InPlaceRecord<'_, '_>) -> RecordHanded {
        RecordHanded::Done
    }
}

/// How many kinds of record there are (`RecordKind`): what the tests count the hands of each by.
#[cfg(test)]
pub(super) const RECORD_KINDS: usize = 7;

/// How the entry of one kind (`DirectSink::entry_of`) hands a record of it.
type KindHand<'a, L, C> = fn(&mut DirectSink<'a, L, C>, &InPlaceRecord<'_, '_>) -> RecordHanded;

/// What an entry (`DirectSink::entry_of`) left after the record it handed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RecordHanded {
    /// Nothing to hand out after it: a record dropped unread, a closed session, a Push whose run
    /// drains it, or a Final whose get the read's delivery hands out.
    Done,
    /// What the session owes the program is handed out after it (`CoopEngine::deliver`).
    Deliver,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> RecordHand for DirectSink<'_, L, C> {
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        // A record of a frame is handed by its kind, whichever caller lent it as an event.
        if let IterationEvent::InPlace(record) = event {
            self.record(record);
            return;
        }
        // A group's event is noted against the group under the lock its step is made under, and
        // dispatched with that lock let go of, as every record's dispatch takes it itself.
        #[cfg(feature = "group")]
        if let Some(group) = &self.group {
            group.notes.note(&event);
        }
        // One no plane reads is handed nothing and calls nothing: the lock stays held across it,
        // so the member named ahead of each datagram's records costs no let-go and no take again.
        if passed_over(&event) {
            self.hand(event);
            return;
        }
        #[cfg(all(feature = "group", feature = "threads", test))]
        if self
            .group
            .as_ref()
            .is_some_and(|group| group.held.is_some())
        {
            self.engine
                .takes
                .group_events_let_go
                .fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(all(feature = "group", feature = "threads"))]
        let held = self.let_go();
        self.hand(event);
        #[cfg(all(feature = "group", feature = "threads"))]
        self.hold_again(held);
    }

    // The one record walk of every face hands each record here, a link's and a group's member's
    // alike: noted against the group as an event is, then handed by its kind.
    fn record(&mut self, record: InPlaceRecord<'_, '_>) {
        #[cfg(feature = "group")]
        if let Some(group) = &self.group {
            group.notes.note(&IterationEvent::InPlace(record));
        }
        // A member's Push is handed under the hold the step is made under, which its hand lets go
        // of before the first callback: the session is taken once for it, not let go of and taken
        // again around it.
        #[cfg(all(feature = "group", feature = "threads"))]
        if record.kind() == RecordKind::Push {
            if let Some(held) = self.group.as_mut().and_then(|group| group.held.take()) {
                self.hand_push_held(held, &record);
                self.hold_again(true);
                return;
            }
        }
        #[cfg(all(feature = "group", feature = "threads", test))]
        if self
            .group
            .as_ref()
            .is_some_and(|group| group.held.is_some())
        {
            self.engine
                .takes
                .group_records_let_go
                .fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(all(feature = "group", feature = "threads"))]
        let held = self.let_go();
        self.hand_record(record);
        #[cfg(all(feature = "group", feature = "threads"))]
        self.hold_again(held);
    }

    // No plane reads a fragment, and the chain it completes is handed out as records. Handed to
    // the face's tables, it would count as a write of them and owe the session's bookkeeping at
    // the face's next look, for every fragment of a stream of long messages.
    fn fragment(&mut self, _fragment: wz_session_core::driver_loop::InPlaceFragment<'_>) {}

    /// A closed session takes no record past the one whose callback closed it.
    // Where the build joins groups, whose walk is the links' walk of this hand, the closed word
    // stops either face's walk at the next record. A build of links alone asks nothing: its walk
    // then has no stop at all, the records after a close refused one by one (`CoopEngine::live`)
    // and the datagram let go with the closed session's link.
    #[cfg(feature = "group")]
    fn takes_another(&mut self) -> bool {
        !self.engine.closed.load(Ordering::Acquire)
    }

    // A group's frame ends its run of Pushes as a link's does: its drains are made at its end,
    // and the replies its session queued while another holder had the row's send place are sent.
    fn end_records(&mut self) {
        // A group's frame whose end owes neither drain (no settle the program owed the face since
        // it last settled, no reply queued while another holder had the row's send place) needs
        // nothing the step's lock keeps out, and ends with it held: each drain takes the session
        // itself where it is owed.
        #[cfg(all(feature = "group", feature = "threads"))]
        if self
            .group
            .as_ref()
            .is_some_and(|group| group.held.is_some() && !group.notes.owes_replies())
            && !self.owes_settle()
        {
            *self.records.after_pushes = false;
            return;
        }
        #[cfg(all(feature = "group", feature = "threads", test))]
        if self
            .group
            .as_ref()
            .is_some_and(|group| group.held.is_some())
        {
            self.engine
                .takes
                .group_frame_ends_let_go
                .fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(all(feature = "group", feature = "threads"))]
        let held = self.let_go();
        self.drain_pushes(false);
        #[cfg(feature = "group")]
        if let Some(group) = &self.group {
            self.engine.drain_group_replies(&group.notes);
        }
        #[cfg(all(feature = "group", feature = "threads"))]
        self.hold_again(held);
    }

    /// A run of a link's units ends once a callback closed the session.
    fn reads_on(&self) -> bool {
        !self.engine.closed.load(Ordering::Acquire)
    }
}

// A group's step walks its reads into the one hand of every face's reads, by the face's walk, and
// tells the departures its end judges to the hand as a sink.
#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> super::group::StepReader
    for DirectSink<'_, L, C>
{
    fn walk<X: FaceRx>(&mut self, reads: &mut X, now_ms: u64) {
        let taken = super::group::walk_reads(reads, now_ms, self);
        #[cfg(test)]
        self.engine
            .takes
            .group_walk_units
            .fetch_add(taken, Ordering::Relaxed);
        #[cfg(not(test))]
        let _ = taken;
    }

    fn end(&mut self, end: &mut dyn FnMut(&mut dyn wz_session_core::driver_loop::EventSink)) {
        end(&mut HandSink::new(self));
    }
}

/// A group's pump in its row, whose slot a read that waits in the group's receive holds, stepped
/// by the read's engine ([`super::group::read_awaited`]).
#[cfg(feature = "group")]
struct AwaitedGroup<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
    engine: &'a CoopEngine<L, C>,
    /// The group's row, whose send place a step's own sends are made through.
    face: &'a DirectFace<L, C>,
    pump: &'a mut super::group::GroupPump<SinkOf<L>, C, GroupOf<L>>,
    /// The Router of the group's face, its members' chains staged there.
    router: &'a mut SessionReassembly,
}

#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> super::group::AwaitedReads
    for AwaitedGroup<'_, L, C>
{
    #[inline]
    fn await_input(&mut self, timeout_us: u64, since_us: u64) -> bool {
        self.pump.await_input(timeout_us, since_us)
    }

    #[inline]
    fn now_us(&mut self) -> u64 {
        self.pump.now_us()
    }

    #[inline]
    fn step(&mut self, most: core::num::NonZeroUsize, now_us: u64) -> bool {
        self.engine
            .step_group(self.face, self.pump, self.router, most, now_us)
    }

    #[inline]
    fn read_to_bound(&self) -> bool {
        self.pump.read_to_bound()
    }

    #[inline]
    fn owed(&mut self, now_us: u64) -> bool {
        self.engine.read_owed(now_us)
    }
}

/// The owner of the place of the one link's parts ([`DirectFace`]).
#[cfg(not(feature = "threads"))]
pub(super) enum DirectOwner {}

// SAFETY: a session whose read steps its one link itself is built in the form of one thread
// (`OneThread`, as `threads` is off): the program calls into the engine from one thread at a
// time, so the place of the link's send part, reached by every send and by the read's making and
// dropping of the link, is reached by one thread at a time, and its value never moves to another
// while a lend of it is under way.
#[cfg(not(feature = "threads"))]
unsafe impl ConfinedOwner for DirectOwner {
    type PlaceLock = wz_host_sync::Flag;
    type Holders = wz_runtime_coop::sync::HeldByOneTask;
}

/// How the place of the one link's parts is held: by the one thread of the session's form.
#[cfg(not(feature = "threads"))]
type DirectLock = wz_runtime_coop::sync::Confined<DirectOwner>;

/// How the place of a face's link's parts is held where a read task reads beside the program's
/// calls: by a lock of its own, of the kind the session's runtime lends each link's values in,
/// since a send of any thread takes the place while the read steps the face's pump.
#[cfg(feature = "threads")]
type DirectLock = SessionLock;

// Such a read reaches a face's values with no session's lock held, under the face's own locks
// (`UnderFaceLocks`): a form with none keeps the round (`build.rs`).
#[cfg(feature = "threads")]
const _: fn(
    PhantomData<crate::form::FormLock>,
) -> PhantomData<wz_runtime_coop::sync::Confined<crate::form::UnderFaceLocks>> =
    core::convert::identity;

/// The link the session's record of the face holds while it is up or in its handshake: a handle
/// on the place of the link's parts, which holds none of them.
pub(super) type DirectWire<L, C> = FaceAt<DirectLock, DirectParts<L, C>, DirectEnd>;

/// The place of the one link's send part.
type DirectSite<L, C> = FaceSite<DirectLock, DirectParts<L, C>>;

/// What a hold of faces' send places reaches through [`FaceTx`] where each face keeps its own
/// place: an operation's hold of every face, a publish's leg that holds one face's place alone, or
/// the take that decides a publish, which holds none.
#[cfg(wz_face_places)]
enum Held<'a, C: ClockSource + 'static, D: ?Sized + DynSink> {
    /// An operation's hold (`CoopEngine::hold_faces`): the faces whose places held a link as the
    /// hold took them in the order of the face table. Reached through the table of its one method,
    /// so what an operation sends through `FaceTx` is one body whatever the engine's links.
    Every(&'a (dyn HeldFaces<C, D> + 'a)),
    /// A publish's leg on the face at place `at` alone, named by the flags its link's end shares
    /// with the read, and that face's wire while its place holds one.
    Alone {
        at: usize,
        face: &'a EndFlags,
        wire: Option<&'a Wire<C, D>>,
    },
    /// The take of the session that decides a publish and reads which faces its legs go to
    /// (`CoopEngine::put_on_faces`), before any face's place is held.
    Deciding,
}

#[cfg(wz_face_places)]
impl<C: ClockSource + 'static, D: ?Sized + DynSink> Clone for Held<'_, C, D> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(wz_face_places)]
impl<C: ClockSource + 'static, D: ?Sized + DynSink> Copy for Held<'_, C, D> {}

/// The faces an operation's hold keeps the send places of, as a send under the hold asks for one.
#[cfg(wz_face_places)]
trait HeldFaces<C: ClockSource + 'static, D: ?Sized + DynSink> {
    /// The wire of the face whose link ends at `end`, through the place this hold keeps: `None`
    /// while the hold does not keep that face's place, `Some(None)` while it keeps it and the
    /// place holds no wire.
    fn wire_of(&self, end: &DirectEnd) -> Option<Option<&Wire<C, D>>>;

    /// The send part of the group whose row lies at place `at`, through the place this hold
    /// keeps: `None` while the hold does not keep that row's place, or the place holds no group's.
    #[cfg(feature = "group")]
    fn group_of(&self, at: usize) -> Option<&dyn super::group::GroupPush>;

    /// What a send told the group whose row lies at place `at`, through the place this hold
    /// keeps, left to the reader (`CoopEngine::group_sent`).
    #[cfg(feature = "group")]
    fn group_told(&self, at: usize);
}

/// The hold of a face's send place an operation keeps in the face (`FacesMark`), with the mark of
/// the hold that keeps it: the set an operation holds is a column of the face table, so a hold of
/// every face takes no storage of its own however many faces the table admits, and none on the
/// stack for each face it holds.
#[cfg(wz_face_places)]
struct KeptSend<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The mark of the operation's hold that keeps the face's place, `0` while none does. Only
    /// the holder of the place writes it, and no two holds alive have one mark, so a hold that
    /// reads its own mark here keeps the place and one that reads any other does not.
    by: core::sync::atomic::AtomicUsize,
    /// The hold, reached only by the hold whose mark `by` holds.
    send: core::cell::UnsafeCell<Option<Kept<L, C>>>,
}

/// A hold of a face's send place kept in the face ([`KeptSend`]), and the wire the place held as
/// it was taken, or, in a group's row, the group's send part, found once so a send under the hold
/// reads it and walks nothing.
#[cfg(wz_face_places)]
struct Kept<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// Let go of as it drops, paying what the place was owed meanwhile.
    _hold: SiteSend<'static, DirectLock, DirectParts<L, C>>,
    wire: Option<NonNull<WireOf<C, L>>>,
    #[cfg(feature = "group")]
    group: Option<NonNull<GroupTxOf<L, C>>>,
}

// SAFETY: `send` is written, read and emptied only by the thread whose hold's mark `by` holds,
// from its take of the face's place to its let go of it (`FacesMark`, which is bound to the thread
// that made it and empties every face it marked in its drop), so no two threads reach it at once
// and a hold kept in it is let go of on the thread that took it. Every other thread reads `by`
// alone, an atomic.
#[cfg(wz_face_places)]
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static> Send for KeptSend<L, C> {}
// SAFETY: as `Send`.
#[cfg(wz_face_places)]
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static> Sync for KeptSend<L, C> {}

#[cfg(wz_face_places)]
impl<L: CoopLinks + 'static, C: ClockSource + 'static> KeptSend<L, C> {
    /// No hold kept.
    fn new() -> Self {
        Self {
            by: core::sync::atomic::AtomicUsize::new(0),
            send: core::cell::UnsafeCell::new(None),
        }
    }

    /// Hold `site`'s send place, waiting for another send that holds it now, and keep the hold
    /// here under `mark`. Nothing is kept while the place holds no parts: no send is owed a face
    /// with no link, and a send to it is lent its place by a try.
    ///
    /// # Safety
    ///
    /// `site` is the place of the face this lies in, which lies where it is until it is dropped;
    /// the calling thread lets go of what it keeps here (`Self::let_go`) before its borrow of the
    /// face ends. What an operation sends through the kept hold reaches the link's send part only
    /// as `LinkTx`, a shared borrow that ends before the hold, and what it sends is made of the
    /// session's state.
    // Where the build writes plans an operation keeps the group rows' places alone, and the
    // tests every face's place through `CoopEngine::hold_faces`.
    #[cfg(any(feature = "group", not(wz_plans), all(test, feature = "std")))]
    unsafe fn keep(&self, site: &DirectSite<L, C>, mark: usize) {
        // SAFETY: the operation reaches the send part only as `LinkTx` (the caller's contract):
        // no handle on a cell of the link leaves the parts and none comes into them.
        let Some(mut send) = (unsafe { site.hold_send() }) else {
            return;
        };
        let tx = send.tx();
        let wire = tx.as_deref().and_then(RowTx::wire).map(NonNull::from);
        #[cfg(feature = "group")]
        let group = tx.as_deref().and_then(RowTx::group).map(NonNull::from);
        let send = ManuallyDrop::new(send);
        let at: *const SiteSend<'_, DirectLock, DirectParts<L, C>> = &*send;
        // SAFETY: read once out of a value that is not dropped. The hold borrows `site`, which lies
        // where it is for as long as the face does, and it is let go of before the caller's borrow
        // of the face ends (the caller's contract): the lifetime it is kept under is not relied on
        // past that.
        let send = unsafe {
            at.cast::<SiteSend<'static, DirectLock, DirectParts<L, C>>>()
                .read()
        };
        // SAFETY: this thread holds the face's place, and no hold kept here outlives its hold of
        // the place, so no other thread reaches the cell, which holds nothing.
        unsafe {
            *self.send.get() = Some(Kept {
                _hold: send,
                wire,
                #[cfg(feature = "group")]
                group,
            });
        }
        self.by.store(mark, Ordering::Relaxed);
    }

    /// The wire the hold marked `mark` reaches through the place it keeps here: `None` while that
    /// hold keeps none here, `Some(None)` while it keeps it and the place holds no wire.
    fn wire_for(&self, mark: usize) -> Option<Option<&WireOf<C, L>>> {
        if self.by.load(Ordering::Relaxed) != mark {
            return None;
        }
        // SAFETY: the mark is the calling hold's own, so this thread keeps the place and is the one
        // that reaches the cell (`Send`'s argument).
        let kept = unsafe { &*self.send.get() };
        // SAFETY: the wire lies in the face's place, which the kept hold holds for as long as the
        // borrow of the cell, and nothing writes it meanwhile: the operation reaches it shared.
        kept.as_ref()
            .map(|kept| kept.wire.map(|wire| unsafe { wire.as_ref() }))
    }

    /// The send part of the group whose row this is, which the hold marked `mark` reaches through
    /// the place it keeps here: `None` while that hold keeps none here, or the place holds no
    /// group's.
    #[cfg(feature = "group")]
    fn group_for(&self, mark: usize) -> Option<&GroupTxOf<L, C>> {
        if self.by.load(Ordering::Relaxed) != mark {
            return None;
        }
        // SAFETY: as in `Self::wire_for`: the mark is the calling hold's own, so this thread alone
        // reaches the cell.
        let kept = unsafe { &*self.send.get() };
        let group = kept.as_ref()?.group?;
        // SAFETY: the send part lies in the place the kept hold holds for as long as the borrow of
        // the cell, and nothing writes it meanwhile: the operation reaches it shared.
        Some(unsafe { group.as_ref() })
    }

    /// Let go of the hold kept here by the hold marked `mark`, paying what the place was owed
    /// meanwhile, as a send's hold does as it drops; nothing where that hold keeps none here.
    fn let_go(&self, mark: usize) {
        if self.by.load(Ordering::Relaxed) != mark {
            return;
        }
        self.by.store(0, Ordering::Relaxed);
        // SAFETY: as in `Self::wire_for`: the mark was this thread's, so it alone reaches the cell.
        drop(unsafe { (*self.send.get()).take() });
    }
}

/// A hold of a face's send place the program keeps across its calls (`CoopEngine::keep_transmit`),
/// with the thread that took it: the place's hold is a lock of that thread, let go of by it alone.
#[cfg(wz_transmit_hold)]
pub(super) struct TransmitKept<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The word of the thread that keeps the hold (`os::current_word`), `0` while none is kept.
    by: core::sync::atomic::AtomicUsize,
    /// The hold, reached only by the thread whose word `by` holds.
    send: core::cell::UnsafeCell<Option<SiteSend<'static, DirectLock, DirectParts<L, C>>>>,
}

// SAFETY: `send` is written and emptied only by the thread whose word `by` holds, from its take
// of the place to its let go of it (`CoopEngine::keep_transmit`, `CoopEngine::let_go_transmit`),
// so no two threads reach it at once; a drop on any other thread forgets the hold rather than let
// go of a lock it does not hold. Every other thread reads `by` alone, an atomic.
#[cfg(wz_transmit_hold)]
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static> Send for TransmitKept<L, C> {}
// SAFETY: as `Send`.
#[cfg(wz_transmit_hold)]
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static> Sync for TransmitKept<L, C> {}

#[cfg(wz_transmit_hold)]
impl<L: CoopLinks + 'static, C: ClockSource + 'static> TransmitKept<L, C> {
    /// No hold kept.
    fn new() -> Self {
        Self {
            by: core::sync::atomic::AtomicUsize::new(0),
            send: core::cell::UnsafeCell::new(None),
        }
    }

    /// Try `site`'s send place once, waiting for nothing, and keep its hold here for the thread
    /// whose word is `me`, the calling one. A place that holds no parts is not held: a link put
    /// in it later is not held either.
    ///
    /// # Safety
    ///
    /// `site` is the place of the face this lies in, which lies where it is until it is dropped,
    /// and `me` is the calling thread's word. Nothing reaches the send part through the hold.
    unsafe fn try_keep(&self, site: &DirectSite<L, C>, me: usize) -> Lend<()> {
        // SAFETY: the hold reaches nothing of the link's send part (the caller's contract): no
        // handle on a cell of the link leaves the parts and none comes into them.
        let send = match unsafe { site.try_hold_send() } {
            Lend::Lent(send) => ManuallyDrop::new(send),
            Lend::Empty => return Lend::Empty,
            Lend::Held => return Lend::Held,
        };
        let at: *const SiteSend<'_, DirectLock, DirectParts<L, C>> = &*send;
        // SAFETY: read once out of a value that is not dropped. The hold borrows `site`, which lies
        // where it is for as long as the face does, and the face's field order drops this before
        // `site`: the lifetime it is kept under is not relied on past that.
        let send = unsafe {
            at.cast::<SiteSend<'static, DirectLock, DirectParts<L, C>>>()
                .read()
        };
        // SAFETY: this thread holds the place, so no hold is kept here by another, and none by this
        // thread either: its hold of every face is taken once (`CoopEngine::keep_transmit`).
        unsafe { *self.send.get() = Some(send) };
        self.by.store(me, Ordering::Release);
        Lend::Lent(())
    }

    /// Let go of the hold kept here by the thread whose word is `me`, the calling one, paying
    /// what the place was owed meanwhile; nothing where that thread keeps none here.
    fn let_go(&self, me: usize) {
        if self.by.load(Ordering::Acquire) != me {
            return;
        }
        self.by.store(0, Ordering::Release);
        // SAFETY: the word was this thread's, so it alone reaches the cell.
        drop(unsafe { (*self.send.get()).take() });
    }
}

#[cfg(wz_transmit_hold)]
impl<L: CoopLinks + 'static, C: ClockSource + 'static> Drop for TransmitKept<L, C> {
    fn drop(&mut self) {
        let by = *self.by.get_mut();
        if by == 0 {
            return;
        }
        let kept = self.send.get_mut().take();
        if by == wz_platform::os::current_word() {
            drop(kept);
        } else {
            // The place's lock is the keeping thread's: let go of here it would be let go of by a
            // thread that does not hold it. The place goes with the face, so nothing waits on it.
            core::mem::forget(kept);
        }
    }
}

/// The faces an operation's hold took the send places of (`CoopEngine::hold_faces`), named by the
/// hold's mark in each (`KeptSend`), and let go of as it drops, in the reverse of the order of the
/// face table they were taken in.
#[cfg(wz_face_places)]
struct FacesMark<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
    engine: &'a CoopEngine<L, C>,
    mark: usize,
    /// A place is let go of by the thread that holds it.
    on_this_thread: PhantomData<*const ()>,
}

#[cfg(wz_face_places)]
impl<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static> FacesMark<'a, L, C> {
    /// A hold of `engine`'s faces that keeps no place yet, under a mark of its own.
    fn new(engine: &'a CoopEngine<L, C>) -> Self {
        Self {
            engine,
            mark: engine.next_mark(),
            on_this_thread: PhantomData,
        }
    }
}

#[cfg(wz_face_places)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> HeldFaces<C, SinkOf<L>>
    for FacesMark<'_, L, C>
{
    fn wire_of(&self, end: &DirectEnd) -> Option<Option<&WireOf<C, L>>> {
        self.engine
            .direct
            .iter()
            .find(|face| end.is_of(&face.end))?
            .kept
            .wire_for(self.mark)
    }

    #[cfg(feature = "group")]
    fn group_of(&self, at: usize) -> Option<&dyn super::group::GroupPush> {
        let group = self.engine.direct.get(at)?.kept.group_for(self.mark)?;
        #[cfg(all(test, feature = "app-transport", feature = "threads"))]
        self.engine.groups_told.fetch_add(1, Ordering::Relaxed);
        Some(group as &dyn super::group::GroupPush)
    }

    #[cfg(feature = "group")]
    fn group_told(&self, at: usize) {
        let Some(row) = self.engine.direct.get(at) else {
            return;
        };
        if let Some(group) = row.kept.group_for(self.mark) {
            self.engine.group_sent(row, group);
        }
    }
}

#[cfg(wz_face_places)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Drop for FacesMark<'_, L, C> {
    // Out of line: every operation lets the faces go through this one body.
    #[inline(never)]
    fn drop(&mut self) {
        for face in self.engine.direct.iter().rev() {
            face.kept.let_go(self.mark);
        }
    }
}

/// What an operation holds where each face keeps its own send place (`CoopEngine::live_on_link`):
/// the session's state, and the place of every face that held a link, taken before it
/// (`FacesMark`); the session's lock is let go of first, then the places, both in the hold's one
/// drop.
#[cfg(wz_face_places)]
struct FacesHeld<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
    core: ManuallyDrop<LiveCore<'a, L, C>>,
    faces: ManuallyDrop<FacesMark<'a, L, C>>,
}

#[cfg(wz_face_places)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> FacesHeld<'_, L, C> {
    /// The session's state, and what an operation sends through: the wire of each face whose
    /// place the hold keeps.
    #[inline(always)]
    fn parts(&mut self) -> (&mut Core<L, C>, LinkTxOf<'_, C, L>) {
        let Self { core, faces } = self;
        (
            &mut core.0,
            FaceTx {
                held: Held::Every(&**faces),
            },
        )
    }
}

#[cfg(wz_face_places)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Drop for FacesHeld<'_, L, C> {
    // Out of line, as `DialHeld`'s drop is: every operation lets the session and the faces'
    // places go through this one body, so each caller's drop is one call.
    #[inline(never)]
    fn drop(&mut self) {
        // SAFETY: this is the hold's drop, so the session is let go of once and nothing reads it
        // after; it goes before the places, which were taken before it.
        unsafe { ManuallyDrop::drop(&mut self.core) };
        // SAFETY: as the session's, once and last.
        unsafe { ManuallyDrop::drop(&mut self.faces) };
    }
}

/// What an operation holds of the faces' send places, taken before the session's lock
/// (`CoopEngine::live_on_link`, `CoopEngine::on_face_legs`, `CoopEngine::on_faces`): a send
/// to a held face writes the wire its hold holds; a send to any other face is lent that face's
/// link by a try of its place, which waits for nothing under the session's lock
/// (`super::send_through`). A build that takes no face beside the dial role's holds that face's
/// place alone, and every face's record names that face, so what it holds is the face's wire: no
/// walk finds it and no try reaches past it. A build whose faces share one send place, the
/// session's lock (`wz_one_send_place`), holds no face's: every send is lent its face's link by a
/// try of the face's place, which no other holder has while the one thread holds the session.
pub(super) struct FaceTx<'a, C: ClockSource + 'static, D: ?Sized + DynSink> {
    /// The faces whose places the hold holds.
    #[cfg(wz_face_places)]
    held: Held<'a, C, D>,
    /// The dial role's wire while its place holds one; a place that holds none is not held, and
    /// a try of it would find no link either.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    wire: Option<&'a Wire<C, D>>,
    /// No face's wire: the hold is the session's lock alone, which reaches every face.
    #[cfg(wz_one_send_place)]
    every: PhantomData<&'a Wire<C, D>>,
    /// The rows a send to a group lends the row's send place of by a try, as a send to a face
    /// lends its link (`GroupPlaces`).
    #[cfg(all(wz_one_send_place, feature = "group"))]
    groups: &'a (dyn GroupPlaces + 'a),
}

/// The groups' rows whose send places a send to a group lends by a try where the faces share one
/// send place, the session's lock (`FaceTx::tell_group`): on the one thread of the form no other
/// holder has a row's place while this one holds the session.
#[cfg(all(wz_one_send_place, feature = "group"))]
trait GroupPlaces {
    /// Hand `tell` the send part the place of the group's row at place `at` holds, lent by a
    /// try; nothing while the place holds no group's.
    fn lend_group(&self, at: usize, tell: &mut dyn FnMut(&dyn super::group::GroupPush));
}

#[cfg(all(wz_one_send_place, feature = "group"))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> GroupPlaces for CoopEngine<L, C> {
    fn lend_group(&self, at: usize, tell: &mut dyn FnMut(&dyn super::group::GroupPush)) {
        let Some(row) = self.direct.get(at) else {
            return;
        };
        let _ = row.site.try_lend(|parts| {
            // SAFETY: the send reaches the send part only as a shared borrow of the lend, which
            // ends before it, and puts nothing into the parts.
            if let Some(group) = unsafe { parts.parts_mut() }.tx().group() {
                #[cfg(all(test, feature = "app-transport", feature = "threads"))]
                self.groups_told.fetch_add(1, Ordering::Relaxed);
                tell(group as &dyn super::group::GroupPush);
                self.group_sent(row, group);
            }
        });
    }
}

/// The faces' legs of the plans are a column of the face table, a row's own.
#[cfg(wz_plans)]
impl<L: CoopLinks + 'static, C: ClockSource + 'static> plan::LegsOf for DirectRows<L, C> {
    fn legs_at(&self, at: usize) -> Option<&plan::FaceLegs> {
        self.get(at).map(|face| &face.legs)
    }
}

/// An operation deciding into a plan (`CoopEngine::begin_plan`): the slot it took and what it
/// holds across its decision.
#[cfg(wz_plans)]
struct Planning<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
    engine: &'a CoopEngine<L, C>,
    slot: PlanSlot<'a>,
    #[cfg(wz_face_places)]
    held: FacesHeld<'a, L, C>,
    #[cfg(not(any(feature = "listen", feature = "group")))]
    held: PlanHeld<'a, L, C>,
}

#[cfg(wz_plans)]
impl<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Planning<'a, L, C> {
    /// The session's state and the legs the decision tells the faces through.
    fn parts(&mut self) -> (&mut Core<L, C>, Legs<'_, C, L>) {
        let Self { engine, slot, held } = self;
        let (core, tx) = held.parts();
        (core, Legs::planned(tx, Draft::new(slot, &engine.direct)))
    }
}

/// What a decision into a plan holds where the dial role's face is the only face
/// (`CoopEngine::hold_for_plan`): the session's state alone, and no face's wire, so a send that
/// is no leg of the plan reaches the face by a try of its place.
#[cfg(all(wz_plans, not(any(feature = "listen", feature = "group"))))]
struct PlanHeld<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(LiveCore<'a, L, C>);

#[cfg(all(wz_plans, not(any(feature = "listen", feature = "group"))))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> PlanHeld<'_, L, C> {
    /// The session's state, and the hold of no face's place.
    fn parts(&mut self) -> (&mut Core<L, C>, LinkTxOf<'_, C, L>) {
        (&mut self.0 .0, FaceTx { wire: None })
    }
}

/// What a pass over a plan's faces left to write (`CoopEngine::write_pass`).
#[cfg(wz_plans)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LegsLeft {
    /// Every leg is written.
    None,
    /// A leg at its turn whose face's send place another sender holds, at this place, the first.
    Held(usize),
    /// Legs whose faces' links had no room for them, and none held.
    #[cfg(feature = "tx-probe")]
    NoRoom,
    /// Legs whose faces are not at their turn, and none held or without room.
    NotAtTurn,
}

/// What a write of a plan's leg to a face by a try of its send place came to
/// (`CoopEngine::write_leg_now`).
#[cfg(wz_plans)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LegWrite {
    /// Written, the face's turn passed on.
    Written,
    /// Another sender holds the face's send place.
    Held,
    /// The face's link had no room for an entry: the rest of the leg keeps the face's turn.
    #[cfg(feature = "tx-probe")]
    NoRoom,
}

#[cfg(wz_plans)]
impl LegWrite {
    /// A write under the face's place that `stopped` for want of room, or wrote the leg whole.
    fn of(stopped: bool) -> Self {
        #[cfg(feature = "tx-probe")]
        if stopped {
            return Self::NoRoom;
        }
        #[cfg(not(feature = "tx-probe"))]
        let _ = stopped;
        Self::Written
    }
}

/// What the write of a leg found refused (`write_entries`): the declaration whose place the
/// face's replay goes back to, whether the leg told the face anything before it, whether it
/// left the replay's Final untold, whether the declaration the plan fails whole
/// (`Plan::whole`) is the one refused or one left untold after it, and whether it is the one
/// refused, which then goes back whole and leaves the face nothing that stands to miss.
#[cfg(wz_plans)]
struct LegRefused {
    row: Option<DeclaredRow>,
    told: bool,
    owes_final: bool,
    whole: bool,
    whole_refused: bool,
    /// Refused for want of room by a writer that may not wait for it, and not by the link
    /// (`refused_for_room`): the face is not excluded for it.
    for_room: bool,
}

/// What the session's reader gives up of a leg whose entries `left` of `entries` its link had
/// no room for (`CoopEngine::write_leg_on`), the write having refused nothing before: the first
/// declaration or Final among them, as a link's refusal of it is told (`write_entries`), so
/// the face's replay goes back to it and tells it and every later one again. `None` where only
/// retractions and replies are left, which are told as they are made or not at all.
#[cfg(all(wz_plans, feature = "tx-probe"))]
fn refused_for_room(plan: &Plan, entries: u16, left: u16) -> Option<LegRefused> {
    let whole = plan.whole();
    let mut found: Option<LegRefused> = None;
    for index in (0..plan::PLAN_ENTRIES).filter(|index| left & (1 << index) != 0) {
        let Some(entry) = plan.entry(index) else {
            continue;
        };
        if !(entry.told.is_declaration() || entry.told.is_final()) {
            continue;
        }
        let fails_whole = whole.is_some() && entry.row == whole;
        match found.as_mut() {
            Some(refused) => {
                refused.owes_final |= entry.told.is_final();
                refused.whole |= fails_whole;
            }
            None => {
                found = Some(LegRefused {
                    row: entry.row,
                    told: (entries & !left) != 0,
                    owes_final: entry.told.is_final(),
                    whole: fails_whole,
                    whole_refused: fails_whole,
                    for_room: true,
                });
            }
        }
    }
    found
}

/// An operation's own message as a plan's write tells it a face: whether that face's link took it,
/// for the operation to be told once the leg is written (`SendTo::told`).
#[cfg(wz_plans)]
struct Noted<'a, C: ClockSource + 'static, D: ?Sized + DynSink> {
    own: &'a dyn SendTo<C, D>,
    took: core::cell::Cell<bool>,
}

#[cfg(wz_plans)]
impl<C: ClockSource + 'static, D: ?Sized + DynSink> SendTo<C, D> for Noted<'_, C, D> {
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        let took = self.own.send_to(actions);
        self.took.set(took);
        took
    }
}

/// Whether the entries `entries` of `plan` tell the operation's own message.
#[cfg(wz_plans)]
fn tells_own(plan: &Plan, entries: u16) -> bool {
    (0..plan::PLAN_ENTRIES)
        .filter(|index| entries & (1 << index) != 0)
        .any(|index| plan.entry(index).is_some_and(|entry| entry.told.is_own()))
}

/// Write the entries `entries` of `plan` to the link whose actions are `actions`, in the plan's
/// order: what the link refused, if it refused a declaration, and the entries left for want of
/// room. After a refused declaration the leg's later declarations and its Final are left to the
/// replay, which tells them again in the replay's order; its retractions are written, as a
/// retraction is told as it is made or not at all. Where the session asks its link for room once
/// and a send found none (`RoomAsk::Tries`), the write stops at that entry, which is unsent, and
/// it and every later entry the write would have told are left for the writer to write again
/// once the link has room (`entries_from`).
#[cfg(wz_plans)]
fn write_entries<C: ClockSource + 'static, D: ?Sized + DynSink>(
    plan: &Plan,
    entries: u16,
    actions: &LinkActions<C, D>,
    own: Option<&dyn SendTo<C, D>>,
) -> (Option<LegRefused>, u16) {
    let mut refused: Option<LegRefused> = None;
    let mut told = false;
    let whole = plan.whole();
    // A refusal before this write was another send's, which its owner read or never will.
    #[cfg(feature = "tx-probe")]
    let _ = actions.take_room_refused();
    for index in (0..plan::PLAN_ENTRIES).filter(|index| entries & (1 << index) != 0) {
        let Some(entry) = plan.entry(index) else {
            continue;
        };
        let fails_whole = whole.is_some() && entry.row == whole;
        if let Some(refused) = refused.as_mut() {
            refused.owes_final |= entry.told.is_final();
            if entry.told.is_declaration() || entry.told.is_final() {
                refused.whole |= fails_whole;
                continue;
            }
        }
        let took = entry.told.tell_link(plan, actions, own);
        #[cfg(feature = "tx-probe")]
        if actions.take_room_refused() {
            let left = entries_from(plan, entries, index, refused.is_some());
            return (refused, left);
        }
        if took {
            told = true;
        } else if refused.is_none() {
            refused = Some(LegRefused {
                row: entry.row,
                told,
                owes_final: false,
                whole: fails_whole,
                whole_refused: fails_whole,
                for_room: false,
            });
        }
    }
    (refused, 0)
}

/// Send the Final of `rid`, of `qos`, over `actions` on the share of the link's room kept for what
/// the session itself must send (`SessionLinkActions::set_link_reserve`), asking once with no wait
/// (`RoomAsk::Tries`), under the face's send place the caller holds: whether the link took it.
/// The share is one slot, which a Final shares with the frames of the link's own life (its
/// handshake, its keep-alive, its close) and with no data: each of those is one small frame its
/// sender sends again or does without when the share is taken, a Final from its row
/// (`FinalHolds::take_unsent`), so the slot is free again once the stream took the one frame in
/// it. A reply in the share could hold it with its query's Final behind it.
#[cfg(wz_finals_kept)]
pub(super) fn send_final_reserved<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    rid: wz_session_core::wire_id::RequestId,
    qos: QosLevel,
) -> bool {
    let ask = actions.set_room_ask(RoomAsk::Tries);
    let reserve = actions.set_link_reserve(true);
    // A refusal before this send was another send's, which its owner read or never will.
    let _ = actions.take_room_refused();
    actions.send_response_final(rid, qos);
    let took = !actions.take_room_refused();
    actions.set_link_reserve(reserve);
    actions.set_room_ask(ask);
    took
}

/// The entries of `entries` a write of `plan` that stopped at entry `at` for want of room
/// leaves to be written again: `at`, which was not sent, and each after it that the write would
/// have told, which after a refused declaration (`refused`) is no declaration and no Final, those
/// being the replay's.
#[cfg(all(wz_plans, feature = "tx-probe"))]
fn entries_from(plan: &Plan, entries: u16, at: usize, refused: bool) -> u16 {
    let mut left = 1 << at;
    for index in (at + 1..plan::PLAN_ENTRIES).filter(|index| entries & (1 << index) != 0) {
        let replayed = refused
            && plan
                .entry(index)
                .is_some_and(|entry| entry.told.is_declaration() || entry.told.is_final());
        if !replayed {
            left |= 1 << index;
        }
    }
    left
}

/// The place the take that decides a publish holds (`FaceTx::deciding`): no row's, so behind a
/// send on any row, a group's among them, the take tries the session again once that send is
/// done (`Holder::room` answering it `Room::Free`) and is dropped on no face, and no face is asked
/// for its room on its behalf; the publish meets each row's own place after the take, where it is
/// dropped on that row alone if at all. Past every face's place, and below the marks of the
/// holders that send on no face.
#[cfg(wz_face_places)]
pub(super) const DECIDING: usize = usize::MAX - 4;

/// The most entries a quiet pass keeps of what its wait found ready (`QuietPass::ready`): a wait
/// that found more has every face's step read its link, as a pass with no wait does.
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
const QUIET_RUN: usize = 8;

/// The word a link's session keeps its due in, as the session's lock kind makes it; a group's
/// session keeps its own due in its row's word of the same kind, and a face's gate on its link the
/// link's generation (`FaceGate`).
pub(super) type LinkWord = <SessionLock as wz_runtime_coop::sync::LockKind>::Word;

/// A face row's gate on its link (`DirectFace::gate`): every send of the link's session resolves
/// the link through it, and the read retires it before the link goes (`DirectFace::drop_pump`), so
/// a send that holds the face's place across the link's loss finds no link and answers that its
/// writer went. It lies in the face's row and not in the session's gate table
/// (`TransportState::row_gates`): the row is built once for the session (`DirectFace::init_at`)
/// and goes with it, so no place on the gate outlives it, and the table's generation would buy
/// nothing for the code it costs.
pub(super) struct FaceGate(RowGate<LinkWord>);

// SAFETY: an atomic word is written and read from any thread. A cell word is the confined form's
// (`UnderCoreLock`), whose links' values are reached under the session's lock alone: the gate is
// placed and retired by the read under that lock, and a send resolves through it only under it.
unsafe impl Sync for FaceGate {}

/// The cell the face's link lies in, which the face's send part keeps until no send holds the
/// link (`DirectParts::held`), its drop retiring the face's gate before the link goes.
type LinkCellOf<L> = RowCell<SinkOf<L>, LinkCount, LinkWord>;

/// A face row's due word (`DirectFace::due_word`): the session lock kind's word, owned by the row
/// and lent to each link the row holds (`wz_session_core::due_word`), so the face table holds the
/// one due of each link in every form.
#[cfg(any(feature = "listen", feature = "group"))]
pub(super) struct RowWord(LinkWord);

// SAFETY: an atomic word is written and read from any thread. A cell word is the confined form's
// (`UnderCoreLock`), whose links' values are reached under the session's lock alone: the link
// writes it under that lock, and a read reads it only under it (`RowWordRead::UNLOCKED`,
// `CoopEngine::link_wait`, `CoopEngine::quiet_dues`).
#[cfg(any(feature = "listen", feature = "group"))]
unsafe impl Sync for RowWord {}

/// Whether a row's due word is read with nothing held (an atomic) or under the session's lock
/// alone (a cell, the confined form's).
#[cfg(any(feature = "listen", feature = "group"))]
trait RowWordRead {
    /// Whether the word is read with nothing held.
    const UNLOCKED: bool;
}

#[cfg(any(feature = "listen", feature = "group"))]
impl RowWordRead for core::sync::atomic::AtomicU64 {
    const UNLOCKED: bool = true;
}

#[cfg(any(feature = "listen", feature = "group"))]
impl RowWordRead for core::cell::Cell<u64> {
    const UNLOCKED: bool = false;
}

/// The session's own due beside its lock (`CoreLock`), where a read task reads the faces on the
/// kept set of its waits: one word as a face row's due is (`RowWord`), in the links' milliseconds,
/// in the one form of a due (`wz_session_core::due_word`). Every hold of the lock writes it as it
/// lets go (`Core::quiet_due_ms`), and a pass on the kept set reads it, with the session's clock,
/// with nothing of the session held (`CoopEngine::quiet_now_us`), as zenoh-pico's read task reads
/// its peers with no look at its session's own timers.
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
pub(super) struct SessionDue<L: CoopLinks + 'static, C: ClockSource + 'static> {
    word: RowWord,
    /// A clone of the session's clock, which shares its source.
    clock: C,
    /// What a hold writes as it lets go, bound by the open, whose bounds of the session's types
    /// the reading needs and a hold's drop does not have.
    due_of: fn(&Core<L, C>) -> u64,
}

#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
impl<L: CoopLinks + 'static, C: ClockSource + 'static> SessionDue<L, C> {
    /// The due of a session no hold has let go of yet: to be looked at at once.
    pub(super) fn new(clock: C, due_of: fn(&Core<L, C>) -> u64) -> Self {
        Self {
            word: RowWord(<LinkWord as wz_session_core::runtime_cell::WordCell>::new(
                wz_session_core::due_word::DUE_READ_ANEW,
            )),
            clock,
            due_of,
        }
    }

    /// Write the due `core` leaves, under the hold that lets it go.
    #[inline]
    pub(super) fn leave(&self, core: &Core<L, C>) {
        wz_session_core::due_word::hold_own(&self.word.0, (self.due_of)(core));
    }

    /// When a wait is to end for the session's own due, in the links' milliseconds
    /// (`wz_session_core::due_word::wait_due_ms`): `0` at once, `NO_DUE` never. A cell word,
    /// the confined form's, is read under the session's lock alone (`RowWord`).
    #[inline]
    fn due_ms(&self) -> u64 {
        wz_session_core::due_word::wait_due_ms(&self.word.0)
    }

    /// When the session next owes a look of its own, on its clock in microseconds, its links'
    /// milliseconds counted from `epoch_us`: `None` where it owes one now, `u64::MAX` for never.
    /// Never past the due, which the word holds rounded down (`Core::quiet_due_ms`).
    #[inline]
    fn due_us(&self, epoch_us: u64) -> Option<u64> {
        match self.due_ms() {
            0 => None,
            due_ms => Some(epoch_us.saturating_add(due_ms.saturating_mul(1000))),
        }
    }
}

/// How long a wait the last pass kept is made again (`CoopEngine::kept_pass`), in milliseconds: until
/// `until_us`, the faces' earliest quiet deadline or due, from the last pass's reading `now_us`,
/// at most `most_ms`. `None` where that instant came by the reading, the pass then gathered whole:
/// a wait bounded at nothing while no face holds input would only spin, where zenoh-pico's read
/// waits no shorter than its socket's timeout (`vendor/zenoh-pico/src/transport/unicast/read.c` @
/// `return _z_socket_wait_readable(&iter, Z_CONFIG_SOCKET_TIMEOUT);`). Never `0` but where
/// `most_ms` is, a read that only looks.
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
fn kept_wait_ms(until_us: u64, now_us: u64, most_ms: u32) -> Option<u32> {
    if until_us <= now_us {
        return None;
    }
    let left_ms = until_us.saturating_sub(now_us).div_ceil(1000);
    Some(u32::try_from(left_ms).unwrap_or(u32::MAX).min(most_ms))
}

/// What one walk of a face's pump left (`CoopEngine::walk_pump`).
struct PumpStep {
    /// Whether the pump ended.
    ended: bool,
    /// When the pump is next due, on the session's clock in microseconds, `u64::MAX` for never.
    due_us: u64,
    /// Whether the step took a unit of the link's input.
    took: bool,
}

/// The receive of a face's link as the face's row holds it, under the face's read slot: the pump,
/// written in its place as the link is placed (`CoopEngine::place_link_session`), and the face's
/// Router, which a group's session of the row stages its members' chains in too. The Router is lent
/// to the pump's receive for each unit it takes through the row's own cell, which the pump was
/// handed at its placing and no other face's pump looks in, so a read that steps this face's pump
/// on one thread and a read that steps another face's on another each find their own face's
/// Router. Walked by the face's read (`FaceRead`) only while the records beside it are held,
/// exactly while the pump is written (`pump_of`).
struct LinkRx<L: CoopLinks + 'static, C: ClockSource + 'static> {
    pump: MaybeUninit<DirectPump<L, C>>,
    router: SessionReassembly,
    lend: LendCell<SessionReassembly>,
    /// The handle on `lend` the pump was handed at its placing, which the lend reaches the cell
    /// through too: the pump's receive writes the cell through this handle, so a lend through any
    /// other path to the cell (one made from the row's `&mut`) would not outlive the receive's
    /// first write. `None` until a pump is placed, and written whenever a pump is.
    place: Option<RouterPlace>,
    /// The face's gate's handle on the link the pump steps, written as the pump is placed
    /// (`CoopEngine::place_link_session`) and retired before it goes (`drop_receive`):
    /// `None` while no link of the gate's is placed.
    placed: Option<RowPlace<SinkOf<L>, LinkWord>>,
    /// What a wait waits on for the link's input, read once as the pump is placed: how a pass that
    /// steps the face with no look tells whether the wait found the link ready
    /// (`CoopEngine::row_turn`). `None` while no pump is written.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    input_on: Option<wz_runtime_coop::session_drive::WaitOn>,
    /// The session of the group whose place the row is, from the first seat its joins owed the row
    /// (`Self::seat_group`); `None` in the row of every other place. Last, so it goes after the
    /// Router its leave ends the members' chains in.
    #[cfg(feature = "group")]
    group: Option<super::group::GroupPump<SinkOf<L>, C, GroupOf<L>>>,
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> LinkRx<L, C> {
    /// The receive of a row whose Router is `router`, no pump written, nothing lent.
    fn new(router: SessionReassembly) -> Self {
        Self {
            pump: MaybeUninit::uninit(),
            router,
            lend: core::cell::Cell::new(None),
            place: None,
            placed: None,
            #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
            input_on: None,
            #[cfg(feature = "group")]
            group: None,
        }
    }

    /// The face's Router.
    #[inline(always)]
    fn router(&self) -> &SessionReassembly {
        &self.router
    }

    /// The face's Router, to sweep or end chains of.
    #[inline(always)]
    fn router_mut(&mut self) -> &mut SessionReassembly {
        &mut self.router
    }

    /// Build the group's session in the row from `seat`, what a join of the group owed it, on
    /// `runtime`'s clock: in the place the row's last session lay in, or, at the group's first
    /// join, in a place made for the group then. Under the session's lock, as the seat's handles
    /// are the group's face's too.
    #[cfg(feature = "group")]
    fn seat_group(
        &mut self,
        face: &DirectFace<L, C>,
        runtime: &CoopRuntime<C>,
        clock: &wz_runtime_coop::CoopTime<C>,
        seat: super::group::GroupSeat<SinkOf<L>, C, GroupOf<L>>,
    ) {
        match &mut self.group {
            Some(pump) => pump.rejoin(seat),
            None => {
                let row = super::group::GroupRowPart::new(
                    runtime.clone(),
                    clock.clone(),
                    NonNull::from(&face.due_word.0),
                    seat.slot(),
                );
                self.group = Some(super::group::GroupPump::new(row, seat))
            }
        }
    }

    /// End the group's session the row holds, which tells the group it leaves, and let its place
    /// go: the session's close. Under the session's lock, or with the engine owned whole, its
    /// stop's own sends through `held`, the hold of the row's send place taken before that lock
    /// (`CoopEngine::leave_group_row`).
    #[cfg(feature = "group")]
    fn leave_group(&mut self, held: Option<GroupRowHold<'_, L, C>>) {
        if let Some(pump) = self.group.take() {
            pump.leave(&mut self.router, held);
        }
    }

    /// Whether the input the link keeps waits for a chain buffer: its pump's last step stopped at a
    /// reliable fragment the session's pool had no buffer for, and the face's Router still finds
    /// none. Such input is not for reading at once: the face is looked at again at each pass, as a
    /// link that waits for a receive buffer is, and read once a chain of any face gives its buffer
    /// back. Read with the pump written and the Router in its place, outside a step.
    // Out of line: asked from the walk's loop and from the facts the read tells, and true only
    // where a pool is contended, it is one body for both.
    #[inline(never)]
    fn waits_for_chain_buffer(&self) -> bool {
        // SAFETY: as `Self::lent`'s.
        unsafe { self.pump.assume_init_ref() }.waits_for_chain_buffer()
            && !self.router.staging_has_room()
    }

    /// The written pump, `pump`'s place, with the Router lent where its receive looks for it for
    /// the length of `step`.
    fn lent<T>(
        pump: &mut MaybeUninit<DirectPump<L, C>>,
        router: &mut SessionReassembly,
        place: Option<RouterPlace>,
        step: impl FnOnce(&mut DirectPump<L, C>) -> T,
    ) -> T {
        // SAFETY: the receive is walked only while the records beside it are held, exactly while
        // the pump is written in its place (`pump_of`).
        let pump = unsafe { pump.assume_init_mut() };
        // SAFETY: a written pump was placed through `Self::placing`, which wrote the place first.
        let place = unsafe { place.unwrap_unchecked() };
        // The row's read lends its own Router to its own pump, one step at a time: nothing else is
        // lent in the cell, so the step keeps nothing of it to put back.
        RouterLend::over(place).lend_alone_for(router, || step(pump))
    }

    /// The place a link's pump is written in, and the handle on the cell its receive looks for
    /// the Router in. The row lies where it was made for the session's life, so the cell does
    /// too, longer than any pump it is handed to; the pump is dropped by the holder of the row's
    /// read slot (`DirectFace::drop_pump`), never inside a lend.
    fn placing(
        &mut self,
    ) -> (
        &mut MaybeUninit<DirectPump<L, C>>,
        RouterLend<SessionReassembly, RouterPlace>,
    ) {
        // SAFETY: the cell lies in the row, unmoved until the row is dropped, after its pump
        // (`DirectFace::init_at`); it is written by the lend alone, through shared references.
        let place = unsafe { PlacedRef::of_place(NonNull::from(&self.lend)) };
        self.place = Some(place);
        (&mut self.pump, RouterLend::over(place))
    }

    /// Whether the Router is lent where the row's pump looks for it now.
    #[cfg(all(test, feature = "std", feature = "listen"))]
    fn router_lent(&self) -> bool {
        self.lend.get().is_some()
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> FaceRx for LinkRx<L, C> {
    fn walk_datagram<F: EventSink>(
        &mut self,
        datagram: LentDatagram<'_>,
        now_ms: u64,
        sink: &mut F,
    ) {
        let Self {
            pump,
            router,
            place,
            ..
        } = self;
        Self::lent(pump, router, *place, |pump| {
            pump.walk_datagram(datagram, now_ms, sink)
        });
    }

    fn take_held<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) -> bool {
        let Self {
            pump,
            router,
            place,
            ..
        } = self;
        Self::lent(pump, router, *place, |pump| {
            pump.take_input_now(now_ms, sink)
        })
    }

    fn serve<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) -> bool {
        // SAFETY: as `Self::lent`'s: walked only while the pump is written.
        unsafe { self.pump.assume_init_mut() }
            .service_due(now_ms, sink)
            .is_some()
    }

    fn time_now(&mut self) -> (u64, bool) {
        // SAFETY: as `Self::lent`'s: walked only while the pump is written.
        let pump = unsafe { self.pump.assume_init_mut() };
        let now_ms = pump.now_ms();
        let due = pump.owes_out_of_band() || pump.due_ms(now_ms).is_some_and(|due| due <= now_ms);
        (now_ms, due)
    }

    fn holds_input(&self) -> bool {
        // SAFETY: as `Self::lent`'s.
        unsafe { self.pump.assume_init_ref() }.link().holds_input()
            && !self.waits_for_chain_buffer()
    }

    fn holds_whole_unit(&self) -> bool {
        // SAFETY: as `Self::lent`'s.
        unsafe { self.pump.assume_init_ref() }
            .link()
            .holds_whole_unit()
            && !self.waits_for_chain_buffer()
    }

    fn established(&self) -> bool {
        // SAFETY: as `Self::lent`'s.
        unsafe { self.pump.assume_init_ref() }.handshake_completed()
    }
}

/// The read column of a face's row (`wz_session_core::face_read`), behind the face's read slot,
/// which a read holds while it steps the pump: the row's receive (`LinkRx`: the link's pump,
/// written in its place here and kept there until it is dropped, the face's Router and, in a
/// group's row, the group's session), and beside it what each step of the pump is handed, held
/// exactly while the pump is written. The row drops it with itself (`drop_receive`).
type RowRead<L, C> = FaceRead<LinkRx<L, C>, Option<LinkRecords<C, SinkOf<L>>>>;

/// Where a quiet pass writes the entries its wait found ready, while they fit: one run the pump
/// holds across its passes (`CoopEngine::pump`), which each pass clears and writes in place and
/// lends its turn (`QuietPass::ready`). A run carried in the pass's value was copied whole at
/// each hand-off between the wait and the turn, four copies of its rows a received message.
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
type ReadyRun = BoundedVec<wz_runtime_coop::session_drive::WaitOn, QUIET_RUN, Static>;

/// What a quiet pass read (`CoopEngine::quiet_pass`, `CoopEngine::pass_on_kept`), the entries
/// its wait found ready aside, which it wrote in the pump's run (`ReadyRun`).
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
#[derive(Clone, Copy)]
struct PassReading {
    /// The session's clock, in microseconds.
    now_us: u64,
    /// The same reading on the epoch the links' sessions measure on.
    now_ms: u64,
    /// Whether every face is to be read as ready: the read made no wait on its entries, or its
    /// wait found more than the run holds.
    every: bool,
}

#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
impl PassReading {
    /// The pass at this reading, whose wait found `ready` ready.
    fn with(self, ready: &[wz_runtime_coop::session_drive::WaitOn]) -> QuietPass<'_> {
        QuietPass {
            now_us: self.now_us,
            now_ms: self.now_ms,
            ready,
            every: self.every,
        }
    }
}

/// What the one take of the session's lock a read makes for the faces found quiet left them
/// (`CoopEngine::quiet_reading`), or a wait the last pass kept made again with no take
/// (`CoopEngine::kept_pass`): the reading of the clock their steps are made at, and what the
/// read's wait found ready.
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
struct QuietPass<'r> {
    /// The session's clock, in microseconds.
    now_us: u64,
    /// The same reading on the epoch the links' sessions measure on.
    now_ms: u64,
    /// The entries the wait found ready, while they fit.
    ready: &'r [wz_runtime_coop::session_drive::WaitOn],
    /// Whether every face is to be read as ready: the read made no wait on its entries, or its
    /// wait found more than `ready` holds.
    every: bool,
}

/// What the session's one reader owns while it sits in the reader's seat (`CoopEngine::seat`),
/// from one read to the next: the buffer its waits are gathered in, and, where a read finds faces
/// quiet (`threads`, with `listen` or `group`), the wait the read task's last pass made, kept
/// where that pass was steady, which the next pass makes again with nothing of the session held
/// (`CoopEngine::wait_on_kept`), as zenoh-pico's read task waits on its peers' sockets.
pub(crate) struct ReaderOwn {
    /// The buffer, where no wait gathered in it is out.
    room: WaitRoom,
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    kept: Option<KeptWait>,
}

impl ReaderOwn {
    /// What a reader owns before its first read: the buffer `room` the open reserved.
    pub(crate) fn new(room: WaitRoom) -> Self {
        Self {
            room,
            #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
            kept: None,
        }
    }
}

/// The wait a steady pass made, kept for the next (`ReaderOwn::kept`): the faces' own entries it
/// stepped with no look, and the reading of the clock its bound is counted from.
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
struct KeptWait {
    /// The wait, its buffer the reader's.
    wait: IdleWait,
    /// The faces' own entries the pass stepped with no look.
    owns: BoundedVec<wz_runtime_coop::session_drive::WaitOn, QUIET_RUN, Static>,
    /// The reading of the clock of the pass, which the next wait's bound is counted from.
    now_us: u64,
}

/// What the pass on a kept wait came to (`CoopEngine::kept_pass`).
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
enum KeptPass {
    /// Made again: the pass's reading.
    Served(PassReading),
    /// Not made: the pass gathers its wait whole, for at most these milliseconds.
    Gather(u32),
    /// The session owes a look of its own: the read ends and the next serves it.
    Owed,
}

/// What one pass stepped of its faces (`CoopEngine::turn_rows`): the faces' own entries it
/// stepped with no look, and whether it turned a face or a group's row whole, or stepped a face
/// whose entry it could not name.
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
struct PassSteps {
    owns: BoundedVec<wz_runtime_coop::session_drive::WaitOn, QUIET_RUN, Static>,
    turned_whole: bool,
}

#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
impl PassSteps {
    /// A pass none of whose faces is stepped yet.
    fn new() -> Self {
        Self {
            owns: BoundedVec::new_static(),
            turned_whole: false,
        }
    }

    /// A face was stepped with no look, its wait entry `own`.
    fn own(&mut self, own: Option<wz_runtime_coop::session_drive::WaitOn>) {
        match own {
            Some(own) if self.owns.push(own).is_ok() => {}
            _ => self.turned_whole = true,
        }
    }

    /// A face or a group's row was turned whole.
    fn whole(&mut self) {
        self.turned_whole = true;
    }

    /// Whether the next pass may make this one's wait again: it stepped a face with no look and
    /// turned nothing whole.
    fn steady(&self) -> bool {
        !self.turned_whole && !self.owns.is_empty()
    }
}

/// A reader inside a pass of the rows, counted while it is (`Takes::readers_inside`), and the most
/// counted at once noted (`Takes::readers_most`).
#[cfg(all(test, feature = "threads"))]
struct ReaderInside<'t>(&'t super::Takes);

#[cfg(all(test, feature = "threads"))]
impl<'t> ReaderInside<'t> {
    fn enter(takes: &'t super::Takes) -> Self {
        let inside = takes.readers_inside.fetch_add(1, Ordering::SeqCst) + 1;
        takes.readers_most.fetch_max(inside, Ordering::SeqCst);
        Self(takes)
    }
}

#[cfg(all(test, feature = "threads"))]
impl Drop for ReaderInside<'_> {
    fn drop(&mut self) {
        self.0.readers_inside.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What a read's wait leaves its turn of the rows (`CoopEngine::turn_rows`), what its wait found
/// ready lent for `'r` from the pump's run.
struct Waited<'r> {
    /// The wait made, its buffer the reader's until the turn keeps or puts it back.
    wait: Option<IdleWait>,
    /// Whether a take of the session's lock told what the wait found already.
    told: bool,
    /// The pass's reading, where faces were found quiet: they are stepped with no look at it.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pass: Option<QuietPass<'r>>,
    /// No run is lent where a build makes no quiet pass.
    #[cfg(not(all(feature = "threads", any(feature = "listen", feature = "group"))))]
    run: PhantomData<&'r ()>,
    /// The time a group's step is to wait in its receive, where the one input the read would
    /// wait on is a group's (`CoopEngine::link_wait`).
    #[cfg(feature = "group")]
    awaited_us: Option<u64>,
}

impl Waited<'_> {
    /// What no wait leaves the turn of the rows: the open's first pass, made at once after its
    /// look (`CoopEngine::pump`), with no wait made, no face found quiet and no group's wait.
    fn none() -> Self {
        Self {
            wait: None,
            told: true,
            #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
            pass: None,
            #[cfg(not(all(feature = "threads", any(feature = "listen", feature = "group"))))]
            run: PhantomData,
            #[cfg(feature = "group")]
            awaited_us: None,
        }
    }
}

/// What the pump of the rows is asked for (`CoopEngine::pump`): which rows it turns, what it
/// waits for and what it answers.
enum Pumping<'p, 's, L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// A read: every row the read reaches, each face's and each group's, then the records handed
    /// out, the connections taken and the jobs run; by the read task (`task`), whose steady pass
    /// keeps its wait for the next.
    Read {
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        task: bool,
    },
    /// The open: the dial role's row alone, its read slot `slot` held by the open, turned until
    /// its link is up or the session ends, what the last turn came to written in `turn`.
    Open {
        slot: RankedGuard<'s, Confined<RowRead<L, C>>>,
        turn: &'p mut LinkTurn,
    },
}

/// What a pass of the pump did with one face's row (`CoopEngine::face_pass`).
enum FacePass {
    /// Passed over: no face, or a face at rest the pass owes no look; a read of the dial role's
    /// face alone passes none.
    #[cfg(any(feature = "listen", feature = "group"))]
    Passed,
    /// Turned (`CoopEngine::row_turn`): its step, `None` where the session closed.
    Turned(Option<FaceStep>),
}

/// What a pass of the pump turns and what it answers (`CoopEngine::turn_rows`), as its
/// `Pumping` asked.
enum Turning<'t> {
    /// A read's pass: every row the read walks, then the records handed out, the connections
    /// taken and the jobs run; the read task's (`task`) keeps its wait where it is steady.
    Read {
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        task: bool,
    },
    /// The open's pass: the dial role's row alone, nothing handed out, taken or run, and what
    /// its turn came to written in the open's turn.
    Open(&'t mut LinkTurn),
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink> Clone for FaceTx<'_, C, D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink> Copy for FaceTx<'_, C, D> {}

impl<'a, C: ClockSource + 'static, D: ?Sized + DynSink> FaceTx<'a, C, D> {
    /// The wire of the face whose record holds `link`, through its place this hold holds: `None`
    /// while that place is not held, and `Some(None)` while it is held and holds no link.
    #[cfg(wz_face_places)]
    #[inline]
    fn held_of<L: CoopLinks + 'static>(
        &self,
        link: &DirectWire<L, C>,
    ) -> Option<Option<&'a Wire<C, D>>> {
        match self.held {
            Held::Every(faces) => faces.wire_of(link.end()),
            Held::Alone { face, wire, .. } => link.end().is_of(face).then_some(wire),
            Held::Deciding => None,
        }
    }

    /// What the take that decides a publish holds of the faces (`CoopEngine::put_on_faces`): no
    /// face's place, its own place [`DECIDING`] asked when it finds the session held.
    #[cfg(wz_face_places)]
    pub(super) const fn deciding() -> Self {
        Self {
            held: Held::Deciding,
        }
    }

    /// Whether this is the take that decides a publish, which holds no face's place: a try of a
    /// face's place under it may find another holder there (`super::send_through`).
    #[cfg(wz_face_places)]
    #[inline]
    pub(super) fn holds_no_place(&self) -> bool {
        matches!(self.held, Held::Deciding)
    }

    /// The wire of the face whose record holds `link`, through its held place: `None` while that
    /// place is not held, and `Some(None)` while it is held and holds no link, which no try of
    /// the place reaches either.
    #[cfg(wz_face_places)]
    #[inline]
    pub(super) fn held_wire<L: CoopLinks + 'static>(
        &self,
        link: &DirectWire<L, C>,
    ) -> Option<Option<&'a Wire<C, D>>> {
        self.held_of(link)
    }

    /// The wire of the dial role's face, which every record's link names in a build that takes
    /// no other: always reached through the hold, so no send under it falls back to a try.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    #[inline(always)]
    pub(super) fn held_wire<L: CoopLinks + 'static>(
        &self,
        _link: &DirectWire<L, C>,
    ) -> Option<Option<&'a Wire<C, D>>> {
        Some(self.wire)
    }

    /// Whether the hold says, before any send, that no send through it reaches a link: where it
    /// holds the dial role's place alone, while that place holds no wire, which a try of it would
    /// not find either.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    #[inline(always)]
    pub(super) fn lends_no_link(&self) -> bool {
        self.wire.is_none()
    }

    /// Whether the hold says, before any send, that no send through it reaches a link: never,
    /// where the face's place a send goes through is found by the send alone (`Self::held_wire`).
    #[cfg(any(wz_face_places, wz_one_send_place))]
    #[inline(always)]
    pub(super) fn lends_no_link(&self) -> bool {
        false
    }

    /// No face's place is held where the faces share the session's lock as their one place: every
    /// send reaches its face by a try of the face's place.
    #[cfg(wz_one_send_place)]
    #[inline(always)]
    pub(super) fn held_wire<L: CoopLinks + 'static>(
        &self,
        _link: &DirectWire<L, C>,
    ) -> Option<Option<&'a Wire<C, D>>> {
        None
    }

    /// Hand `tell` the send part of the group whose row lies at place `at`, through the row's
    /// send place this hold keeps: an operation's hold of every face keeps each group's row's, a
    /// publish's leg keeps none. Nothing while the row's place is not kept, or holds no group's.
    #[cfg(all(wz_face_places, feature = "group"))]
    pub(super) fn tell_group(&self, at: usize, tell: impl FnOnce(&dyn super::group::GroupPush)) {
        let Held::Every(faces) = self.held else {
            return;
        };
        if let Some(group) = faces.group_of(at) {
            tell(group);
            faces.group_told(at);
        }
    }

    /// Hand `tell` the send part of the group whose row lies at place `at`, the row's send place
    /// lent by a try, as each face's link is where the faces share one send place
    /// (`GroupPlaces`). Nothing while the row's place holds no group's.
    #[cfg(all(wz_one_send_place, feature = "group"))]
    pub(super) fn tell_group(&self, at: usize, tell: impl FnOnce(&dyn super::group::GroupPush)) {
        let mut tell = Some(tell);
        self.groups.lend_group(at, &mut |group| {
            if let Some(tell) = tell.take() {
                tell(group);
            }
        });
    }

    /// Every leg reaches every face where a publish hands out one leg: the dial role's face, where
    /// it is the only face and a leg is handed only to a face whose place it holds, and each face,
    /// where the faces share one send place (`CoopEngine::on_faces`).
    #[cfg(not(wz_face_places))]
    #[inline(always)]
    pub(super) fn reaches<L: CoopLinks + 'static>(&self, _link: &DirectWire<L, C>) -> bool {
        true
    }

    /// The wire of the face a publish's leg holds alone, while its place holds one: what the
    /// leg's send writes with that face's send place held and nothing of the session. `None`
    /// for a hold that reaches every face, or a place that holds no link.
    #[cfg(wz_face_places)]
    pub(super) fn alone_wire(&self) -> Option<&'a Wire<C, D>> {
        match self.held {
            Held::Alone { wire, .. } => wire,
            _ => None,
        }
    }

    /// The dial role's wire, while its place holds one: every leg holds that face alone.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    pub(super) fn alone_wire(&self) -> Option<&'a Wire<C, D>> {
        self.wire
    }

    /// None where the faces share one send place: the one leg holds no face's alone.
    #[cfg(wz_one_send_place)]
    pub(super) fn alone_wire(&self) -> Option<&'a Wire<C, D>> {
        None
    }

    /// The place of the face a publish's leg holds alone, which a droppable leg that finds the
    /// session held answers for (`LinkRooms::for_held`); `None` for a hold that reaches every
    /// face.
    #[cfg(wz_face_places)]
    pub(super) fn leg_place(&self) -> Option<usize> {
        match self.held {
            Held::Every(_) => None,
            Held::Alone { at, .. } => Some(at),
            Held::Deciding => Some(DECIDING),
        }
    }

    /// The dial role's face, at the first place, which every leg holds alone.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    pub(super) fn leg_place(&self) -> Option<usize> {
        Some(0)
    }

    /// None where the faces share one send place: the one leg reaches every face.
    #[cfg(wz_one_send_place)]
    pub(super) fn leg_place(&self) -> Option<usize> {
        None
    }

    /// Wait for room for a blocking message of `priority` on the link of the face a publish's
    /// leg holds alone, with that face's send place held and nothing of the session
    /// (`SessionLinkActions::wait_for_wire_room`). A hold that reaches every face, or a place
    /// that holds no link, waits for nothing: the send answers for itself. A build that sends each
    /// face's leg alone after the take that decides a put has the send wait for that room itself,
    /// with the face's place held and nothing of the session (`CoopEngine::put_on_faces`).
    #[cfg(not(wz_face_places))]
    pub(super) fn wait_for_room(
        &self,
        priority: wz_session_core::qos::Priority,
    ) -> Result<wz_session_core::session_actions::WireRoom, SendWireError> {
        match self.alone_wire() {
            Some(wire) => wire.actions.wait_for_wire_room(priority),
            None => Ok(wz_session_core::session_actions::WireRoom::Send),
        }
    }
}

/// What an operation holds where the dial role's face is the only face
/// (`CoopEngine::live_on_link`): the session's state, and the face's send place, taken before
/// it, both let go of in one body as the hold drops, the session's lock first.
#[cfg(not(any(feature = "listen", feature = "group")))]
struct DialHeld<'a, L: CoopLinks + 'static, C: ClockSource + 'static> {
    core: ManuallyDrop<LiveCore<'a, L, C>>,
    send: ManuallyDrop<Option<SiteSend<'a, DirectLock, DirectParts<L, C>>>>,
    /// The wire `send` reaches, found once as the place was held: it lies in the face's place,
    /// not in the hold, so it stays where it is while the hold is moved and kept.
    wire: Option<NonNull<WireOf<C, L>>>,
}

#[cfg(not(any(feature = "listen", feature = "group")))]
impl<L: CoopLinks + 'static, C: ClockSource + 'static> DialHeld<'_, L, C> {
    /// The session's state, and what an operation sends through: the face's wire while its
    /// place is held and holds one.
    #[inline(always)]
    fn parts(&mut self) -> (&mut Core<L, C>, LinkTxOf<'_, C, L>) {
        // SAFETY: the wire lies in the face's place, which does not move (`DirectFace`) and which
        // `send` holds for as long as `self` lives, so no other holder reaches it meanwhile; the
        // operation reaches it only through the shared borrow handed out here, which ends with
        // the borrow of `self`, and nothing of `self` writes it.
        let wire = self.wire.map(|wire| unsafe { wire.as_ref() });
        (&mut self.core.0, FaceTx { wire })
    }
}

#[cfg(not(any(feature = "listen", feature = "group")))]
impl<L: CoopLinks + 'static, C: ClockSource + 'static> Drop for DialHeld<'_, L, C> {
    // Out of line, as `LiveCore`'s drop is: every operation lets the session and the face's place
    // go through this one body.
    #[inline(never)]
    fn drop(&mut self) {
        // SAFETY: this is the hold's drop, so the session is let go of once and nothing reads it
        // after; it goes before the place, which was taken before it.
        unsafe { ManuallyDrop::drop(&mut self.core) };
        // SAFETY: as the session's, once and last.
        unsafe { ManuallyDrop::drop(&mut self.send) };
    }
}

/// The send part of the one link's session, held in the face's place apart from the session's
/// state and from the receive part the read steps (`RowRead`): the link's wire, which a send
/// writes. The pump's stack is the link's own, so the parts name it.
pub(super) struct DirectParts<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// What a send writes: the link's session, which the session's sends are lent, or, in a
    /// group's row, the group's send part.
    tx: RowTx<L, C>,
    /// What the link's parts keep beside its wire, which a group's row holds none of. Declared
    /// after the send part, so the wire goes before them. Never read: what it keeps is its drop.
    _link: Option<LinkCells<L, C>>,
    of: PhantomData<fn() -> L>,
}

/// The send part of a group's row over the stack `L` (`group::GroupTx`).
#[cfg(feature = "group")]
pub(super) type GroupTxOf<L, C> = super::group::GroupTx<SinkOf<L>, C, GroupOf<L>>;

/// A hold of a group's row's send place, as a get's leg to the group holds it before the
/// session's lock (`CoopEngine::ask_legs`): the group's send part, held until the hold drops.
#[cfg(feature = "group")]
pub(super) struct GroupRowHold<'a, L: CoopLinks + 'static, C: ClockSource + 'static> {
    send: SiteSend<'a, DirectLock, DirectParts<L, C>>,
}

#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + 'static> GroupRowHold<'_, L, C> {
    /// The group's send part the held place holds.
    pub(super) fn tx(&mut self) -> Option<&GroupTxOf<L, C>> {
        self.send.tx().and_then(|tx| tx.group())
    }

    /// Put `tx`, the send part of a join of the group, in the held place, in the place of the join
    /// before's.
    pub(super) fn place_tx(&mut self, tx: GroupTxOf<L, C>) {
        if let Some(parts) = self.send.tx() {
            *parts = RowTx::Group(tx);
        }
    }
}

/// A step's own sends are made through the hold the read took of the group's row's send place.
#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + 'static>
    super::group::HeldRow<SinkOf<L>, C, GroupOf<L>> for GroupRowHold<'_, L, C>
{
    fn tx(&mut self) -> Option<&GroupTxOf<L, C>> {
        GroupRowHold::tx(self)
    }
}

/// What a send writes through a row's send place (`SendParts::Tx`): a link's wire, or, where the
/// row is a group's, the group's send part (`group::GroupTx`).
pub(super) enum RowTx<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The link's session while the link is up or in its handshake.
    Wire(Option<WireOf<C, L>>),
    /// The send part of the group whose row this is.
    #[cfg(feature = "group")]
    Group(GroupTxOf<L, C>),
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> RowTx<L, C> {
    /// The link's wire, while the row is a link's and holds one.
    pub(super) fn wire(&self) -> Option<&WireOf<C, L>> {
        match self {
            Self::Wire(wire) => wire.as_ref(),
            #[cfg(feature = "group")]
            Self::Group(_) => None,
        }
    }

    /// The group's send part, while the row is a group's.
    #[cfg(feature = "group")]
    pub(super) fn group(&self) -> Option<&GroupTxOf<L, C>> {
        match self {
            Self::Group(group) => Some(group),
            Self::Wire(_) => None,
        }
    }
}

/// What a link's parts keep beside its wire (`DirectParts`), each held for its drop alone.
struct LinkCells<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The actions of the link, which lie in the face's row, dropped there as these parts go,
    /// after the wire, which holds a reference to them: held for that drop alone, read by none.
    _placed: PlacedActions<L, C>,
    /// The cell the link lies in, kept until the parts go: a send that holds the place reads the
    /// link through the face's gate, and the parts go only with the place free of every send.
    /// Declared after the actions, so the session's actions go before the link does. Never read:
    /// what it keeps is its drop.
    _held: Option<LinkCellOf<L>>,
}

/// The actions of a link placed in a face's row, with the two halves they hold.
type RowActions<L, C> = wz_runtime_coop::transport::ActionsCellOf<Face<C, L>>;

/// The place in a face's row its link's actions lie in while the link is placed: written by the
/// placing (`CoopEngine::place_link_session`, `PumpPlace::actions`) and dropped by the parts
/// that hold the link's wire as they go (`PlacedActions`). Every other holder of the actions (the
/// pump and its binding, the records, the wire, the record's count) reaches them by a reference
/// that counts nothing (`CoopActions`), let go of before the parts are.
struct ActionsRoom<L: CoopLinks + 'static, C: ClockSource + 'static>(
    core::cell::UnsafeCell<MaybeUninit<RowActions<L, C>>>,
);

// SAFETY: the room holds a value only from a placing to the drop of the parts made with it, and is
// reached only through the references the placing made on the actions, held under the holds a
// counted cell's handles on them were held under (the face's read slot, its send place, the
// session's lock); the actions are of the session's lock kind (`SessionLock`), as they were in
// their cell of the session's table, which every thread that holds one of those reached.
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static> Send for ActionsRoom<L, C> {}
// SAFETY: as `Send`.
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static> Sync for ActionsRoom<L, C> {}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> ActionsRoom<L, C> {
    /// The place the actions are written in.
    fn place(&self) -> NonNull<RowActions<L, C>> {
        // SAFETY: a cell's pointer is never null.
        unsafe { NonNull::new_unchecked(self.0.get().cast::<RowActions<L, C>>()) }
    }
}

/// The parts' hold of the actions their link placed in the face's row: dropped there as the parts
/// are, on whichever thread drops them, and, with `threads`, the row's word that says they are
/// placed (`DirectFace::actions_placed`) cleared after them, which a placement that finds set
/// owes the made link its handshake until the read pays the place (`DirectFace::owes_placing`).
struct PlacedActions<L: CoopLinks + 'static, C: ClockSource + 'static> {
    actions: NonNull<RowActions<L, C>>,
    #[cfg(feature = "threads")]
    word: NonNull<AtomicBool>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> PlacedActions<L, C> {
    /// The hold of the actions the placing of `face`'s link wrote in its row, marked placed until
    /// the hold goes.
    fn of(face: &DirectFace<L, C>) -> Self {
        #[cfg(feature = "threads")]
        face.actions_placed.store(true, Ordering::Release);
        Self {
            actions: face.actions.place(),
            #[cfg(feature = "threads")]
            word: NonNull::from(&face.actions_placed),
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> Drop for PlacedActions<L, C> {
    fn drop(&mut self) {
        // SAFETY: the room lies in the face's row, where it stays for the engine's life
        // (`DirectFace::init_at`), and holds the actions the placing wrote, which nothing but
        // this hold drops; the parts' wire, the one holder of a reference to them left, went
        // before this (`DirectParts`' fields), the pump and the records before the parts
        // (`DirectFace::drop_link`), and the record's count before the link was let go of.
        unsafe { core::ptr::drop_in_place(self.actions.as_ptr()) };
        // SAFETY: the word lies in the same row, written through shared references alone.
        #[cfg(feature = "threads")]
        unsafe { self.word.as_ref() }.store(false, Ordering::Release);
    }
}

// SAFETY: the handles on cells of the link that the parts hold (the wire's actions and the link's
// own cell, `LinkCells::_held`) are made by the link's making (`CoopEngine::place_link_session`), under
// the session's lock with the read's slot held, and dropped by the read with its slot held too
// (`DirectFace::drop_link`, `SiteDebt::pay`): the
// session's record of the face holds a handle on the place, none on the parts, and a send reaches
// the wire only through a hold of the place; the one handle the record keeps on a cell of the link
// (`resource-snapshot`, the actions', `KernelCount`) is made and dropped under the session's lock.
// The receive part's handles on the same cells (the pump's link, the records' actions) are made
// and dropped by the read alone, under its slot; the cells they share are reached through the
// link's own cells, of the session's lock kind. Nothing of the parts is bound to a thread, and
// their place is reached by one thread at a time: the one of the session's form (`DirectOwner`),
// or, with `threads`, the holder of the place's own lock (`DirectLock`); a change of the place
// a look at the life could not make under the session's lock is the read's, with its slot held
// (`SiteDebt::pay`). The parts' hold of the actions the link placed in the face's row
// (`PlacedActions`) names the row's room and, with `threads`, an atomic of the row, both of which
// outlive the parts; its drop drops the actions there and stores to the atomic on whichever thread
// drops the parts, the actions being of the session's lock kind as in their cell they were.
// A group's row holds the group's send part instead (`RowTx::Group`): a handle on the group's
// transmit state in its row of the table of groups, which outlives every row of the face table,
// and other handles on the same state lie in the group's join; each reach of that state, through
// this handle or another, is made with the session's lock held, so one thread at a time.
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static> FaceParts for DirectParts<L, C> {}

/// What a link's making hands the face's send part (`DirectParts::holding`), carried to the place
/// in one value.
struct PartsMade<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The link's wire.
    wire: WireOf<C, L>,
    /// The actions the link placed in the face's row.
    placed: PlacedActions<L, C>,
    /// The link's cell, where the face's gate holds the link.
    held: Option<LinkCellOf<L>>,
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> DirectParts<L, C> {
    /// The parts of the link `made` made.
    fn holding(made: PartsMade<L, C>) -> Self {
        let PartsMade { wire, placed, held } = made;
        Self {
            tx: RowTx::Wire(Some(wire)),
            _link: Some(LinkCells {
                _placed: placed,
                _held: held,
            }),
            of: PhantomData,
        }
    }

    /// The parts of a group's row: the group's send part alone.
    #[cfg(feature = "group")]
    fn group(tx: GroupTxOf<L, C>) -> Self {
        Self {
            tx: RowTx::Group(tx),
            _link: None,
            of: PhantomData,
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> WireParts for DirectParts<L, C> {
    type Wire = WireOf<C, L>;

    #[cfg(any(feature = "resource-snapshot", feature = "link-facts"))]
    type Count = KernelCount<C, SinkOf<L>>;

    fn wire(&self) -> Option<&WireOf<C, L>> {
        self.tx.wire()
    }

    /// The parts define no debt of their own: every send of the session reaches the wire through
    /// the link's place, taken before the session's lock, and waits for its holder, so none is
    /// owed.
    fn pay(&mut self, _owed: u32) {}
}

/// What the session's record of the one link keeps of what the link's session counts: a handle on
/// the link's actions, whose kernel, beside them in their cell, holds the meter its receive path
/// counts into (`resource-snapshot`), and whose link's transmit half counts the frames it did not
/// write (`link-facts`), apart from the place of the link's parts, so the record reads and retires
/// the link, and a program asks what it lost, with no lend of that place.
/// Made with the link's wire, before the wire goes into its place, and dropped with the record's
/// handle on the place, both under the session's lock; the record's life follows no rule of the
/// read's slot, so the handle counts, and the actions' cell is given back once the parts' handles
/// go too.
#[cfg(any(feature = "resource-snapshot", feature = "link-facts"))]
pub(super) struct KernelCount<C: ClockSource + 'static, D: ?Sized + DynSink>(LinkHandle<C, D>);

#[cfg(any(feature = "resource-snapshot", feature = "link-facts"))]
impl<C: ClockSource + 'static, D: ?Sized + DynSink> MessageCount for KernelCount<C, D> {
    #[cfg(feature = "resource-snapshot")]
    fn reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.0.core.rx_intervals.reading()
    }

    #[cfg(feature = "link-facts")]
    fn lost_frames(&self) -> u64 {
        self.0.link.tx.lost_frames()
    }
}

/// A send writes the link's wire, through a hold of its place.
impl<L: CoopLinks + 'static, C: ClockSource + 'static> SendParts for DirectParts<L, C> {
    type Tx = RowTx<L, C>;

    fn tx(&mut self) -> &mut RowTx<L, C> {
        &mut self.tx
    }
}

/// What each step of the pump of the row `read` reads is handed: `None` while no pump is written.
#[inline(always)]
fn records_of<L: CoopLinks + 'static, C: ClockSource + 'static>(
    read: &RowRead<L, C>,
) -> Option<&LinkRecords<C, SinkOf<L>>> {
    read.beside().as_ref()
}

/// The pump of the row `read`, `None` while none is written.
#[inline(always)]
fn pump_of<L: CoopLinks + 'static, C: ClockSource + 'static>(
    read: &RowRead<L, C>,
) -> Option<&DirectPump<L, C>> {
    records_of(read)?;
    // SAFETY: the records are held exactly while the pump is written in its place
    // (`CoopEngine::place_link_session`, `drop_receive`).
    Some(unsafe { read.rx().pump.assume_init_ref() })
}

/// Whether the handshake of the link the row `read` holds completed, read off the read's own
/// handle on its actions, so a look lends nothing of the face's send place. `false` while no pump
/// is written.
#[inline(always)]
fn established_of<L: CoopLinks + 'static, C: ClockSource + 'static>(read: &RowRead<L, C>) -> bool {
    records_of(read).is_some_and(|records| records.actions.handshake_completed())
}

/// Why the link's session ended, read off the read's own handle on its actions as
/// [`established_of`] reads the handshake; unstated while no pump is written or nothing was told.
#[inline(always)]
fn end_cause_of<L: CoopLinks + 'static, C: ClockSource + 'static>(
    read: &RowRead<L, C>,
) -> wz_session_core::link::LinkCause {
    records_of(read).map_or(wz_session_core::link::LinkCause::UNSTATED, |records| {
        records.actions.end_cause()
    })
}

/// Drop the pump of the row `read`, when one is written, and what its steps are handed, the link
/// retired first. The row's words are left as they stand: what holds the slot as the row goes has
/// no wait to end.
fn drop_receive<L: CoopLinks + 'static, C: ClockSource + 'static>(read: &mut RowRead<L, C>) {
    // Every send that resolves the link from here on finds none, a send that holds the place
    // now among them, before anything of the link goes.
    let (rx, records) = read.parts_mut();
    if let Some(placed) = rx.placed.take() {
        placed.retire();
    }
    if records.take().is_some() {
        // SAFETY: the records are held exactly while the pump is written in its place
        // (`CoopEngine::place_link_session`), and no step of it is under way: a step holds
        // the slot borrowed, as this does.
        unsafe { rx.pump.assume_init_drop() };
    }
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    {
        rx.input_on = None;
    }
}

/// What the holder of a face's read slot does to the row's link, the row's read column `read`
/// the slot it holds: each writes the row's words, which the holder reaches as it reaches the slot.
impl<L: CoopLinks + 'static, C: ClockSource + 'static> DirectFace<L, C> {
    /// Tell the face's send place what the step of the pump begun at `mark` left of the link,
    /// read off the read's own handles on it (the pump's link and the records' actions), so a
    /// look at the face lends nothing of the place: whether the link owes its stack a write, its
    /// input and its session's state, and, with `listen`, the node it reached, once. The read is
    /// the facts' one teller (`SiteFacts`): it holds the slot. `took`: whether the step took a
    /// unit of the link's input, a step that took none leaving none to read at once
    /// (`ReadFacts::after_step`). Nothing while no pump is written.
    fn tell_facts(&self, read: &RowRead<L, C>, mark: WriteMark, took: bool) {
        let (Some(records), Some(pump)) = (records_of(read), pump_of(read)) else {
            return;
        };
        let link = pump.link();
        let facts = self.site.facts();
        facts.read_wrote(mark, link);
        let actions = &records.actions;
        // The node a refused handshake's admission was asked about counts as the node its link
        // reached, as the record's own read of it does (`LinkSession::node`). Told before the
        // session's state: a reader that finds the handshake over (another thread's look at the
        // face's life) finds the node and the link's direction told with it, which the judging of
        // a second link to the node reads (`LinkSupervisor::read_dial_node`).
        #[cfg(feature = "listen")]
        if !facts.has_node() {
            if let Some(node) = actions
                .peer_session_zid()
                .or_else(|| actions.link_admission_node())
            {
                facts.tell_node(&node, !actions.link_accepted());
            }
        }
        let mut told = ReadFacts::of_link(
            link,
            actions.handshake_completed(),
            actions.close_reason_word(),
        )
        .after_step(took);
        // Input kept for a chain buffer is not read at once, and the face is looked at each pass
        // until a buffer comes back (`LinkRx::waits_for_chain_buffer`).
        if read.rx().waits_for_chain_buffer() {
            told.holds_input = false;
            told.waits_for_buffer = true;
        }
        facts.tell(told);
    }

    /// Drop the pump, when one is written, and what its steps are handed: its deadlines go with
    /// it. The wire stays, for the session's record of the link to close.
    fn drop_pump(&self, read: &mut RowRead<L, C>) {
        drop_receive(read);
        // A deadline of the pump left behind would have each read's wait end at once while no
        // pump is stepped to move it on.
        self.read.due.set_pump_us(u64::MAX);
        // The lend of the row's due word ends with the link: whatever still holds the link's
        // halves writes the word no more. Under the slot, which the row's link is stepped under,
        // and in the confined form under the session's lock, as every reach of a link's values is.
        #[cfg(any(feature = "listen", feature = "group"))]
        wz_session_core::due_word::end_lend(&self.due_word.0);
    }

    /// Drop the link whole, as the session's record of the link goes: its pump, then its wire in
    /// the face's send place. Never inside a lend of the place. Never inlined: a link goes at its
    /// handshake's end, at its loss, before the next is placed and where the read lets go of it
    /// (`Self::let_go`), and each of those carries a call to one body rather than a copy of the
    /// drop of the pump's and the wire's parts.
    #[inline(never)]
    fn drop_link(&self, read: &mut RowRead<L, C>) -> SiteDebt<L, C> {
        self.drop_pump(read);
        // A plan's leg decided on this link is not written on the next: that link's replay tells
        // its peer everything the session holds.
        #[cfg(wz_plans)]
        self.legs.link_changed();
        SiteDebt::empty(&self.site)
    }

    /// [`Self::drop_link`] where the session's record of the face is at hand: the record let go of
    /// its wire first, so what the link's session counted was retired through the actions before
    /// the parts drop them. A debug build holds every such drop to that order.
    fn drop_recorded_link(
        &self,
        session: &SessionState<FaceRec<C, L>>,
        read: &mut RowRead<L, C>,
    ) -> SiteDebt<L, C> {
        debug_assert!(
            session
                .faces
                .face(self.at())
                .is_none_or(|record| record.link.wire().is_none()),
            "a face's link is dropped only once its record holds no wire"
        );
        self.drop_link(read)
    }

    /// Whether a link placed in the row now would find the last link's actions still placed
    /// (`Self::actions_placed`), its pump and its place let go of first as a placement lets go of
    /// them: the place held by a send, so the parts that hold those actions stay in it until the
    /// read pays it (`SiteDebt::pay`). The made link's handshake is then owed, kept with the link
    /// in the face's record.
    #[cfg(feature = "threads")]
    fn owes_placing(&self, read: &mut RowRead<L, C>) -> (SiteDebt<L, C>, bool) {
        let debt = self.drop_link(read);
        (debt, self.actions_placed.load(Ordering::Acquire))
    }

    /// Let go of the link: the link a dial made is let go of, the pump goes, and the face's send
    /// place is emptied, or owed its emptying while a send holds it (`SiteDebt::empty`), which
    /// the holder of the slot pays. The life of the face's record was closed, and a dial under way
    /// in it let go of, by the session's end of its links (`end_links`).
    fn let_go(&self, read: &mut RowRead<L, C>) -> SiteDebt<L, C> {
        self.drop_link(read)
    }

    /// Let go of the receive half of the link: the link a dial made, with any handshake owed it,
    /// and the pump. The parts in the face's place are left there, for the face's drop.
    fn let_go_receive(&self, read: &mut RowRead<L, C>) {
        self.drop_pump(read);
    }

    /// Let go of all the face's link held, its wire in the send place too, as a face taken beside
    /// the dial role's goes with its link: the row is the next taken face's as the open made it.
    #[cfg(feature = "listen")]
    fn clear(&self, read: &mut RowRead<L, C>) -> SiteDebt<L, C> {
        let debt = self.let_go(read);
        self.read.due.set_life_us(u64::MAX);
        debt
    }
}

/// The change of a face's send place a hold of the session's lock made: the place emptied of the
/// parts it holds, or given new parts, the ones it holds let go of. Where another thread may hold
/// the place (`threads`) the change is a try, and a try that finds the place held leaves the change
/// owed: a value of the hold that made it, carried out once the session's lock is let go of, with
/// the face's read slot held ([`Self::pay`]), as a read takes a face's place before the session's
/// lock. The parts the place still holds keep the last link's cell until then
/// (`LinkCells::_held`), so a send that holds the place reads it whole while the face's gate
/// already answers every resolve after the retire with no link. Where no other thread holds the
/// place the change is made at once and nothing is owed.
#[must_use = "a change of a face's place owed is paid once the session's lock is let go of"]
pub(super) struct SiteDebt<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The place to be emptied (`Some(None)`) or given these parts; `None` when nothing is owed.
    #[cfg(feature = "threads")]
    change: Option<Option<FaceHeld<DirectParts<L, C>>>>,
    #[cfg(not(feature = "threads"))]
    change: core::marker::PhantomData<fn() -> (L, C)>,
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> SiteDebt<L, C> {
    /// Nothing owed.
    pub(super) const NONE: Self = Self {
        #[cfg(feature = "threads")]
        change: None,
        #[cfg(not(feature = "threads"))]
        change: core::marker::PhantomData,
    };

    /// Empty `site`, the face's send place, of the parts it holds, under the session's lock: the
    /// parts dropped where they lie (`FaceSite::drop_parts`), not moved out to be dropped. No
    /// part's drop reaches the place: the wire's session, the actions in the row and the link's
    /// cell hold no handle on it (the face's record holds the one, `FaceAt`); their drops end the
    /// session's machine, give a lent slot back through the row's gate, retire that gate and let
    /// the link go. A drop that tried the place would find it held, as the drop is a lend of it.
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    fn empty(site: &DirectSite<L, C>) -> Self {
        site.drop_parts();
        Self::NONE
    }

    /// Put the parts `make` makes in `site`, the face's send place, under the session's lock:
    /// made where the place keeps them (`FaceSite::hold_made`), into a place the drop of the last
    /// link emptied (`DirectFace::drop_link`), so no value of the whole parts is moved in or out.
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    fn fill(site: &DirectSite<L, C>, make: impl FnOnce() -> FaceHeld<DirectParts<L, C>>) -> Self {
        site.hold_made(make);
        Self::NONE
    }

    /// Empty `site`, the face's send place, of the parts it holds, under the session's lock: by a
    /// try, since a send that holds the place may wait for that lock, and owed when the try finds
    /// the place held.
    #[cfg(feature = "threads")]
    fn empty(site: &DirectSite<L, C>) -> Self {
        let change = match site.try_take() {
            wz_runtime_coop::sync::Lend::Held => Some(None),
            wz_runtime_coop::sync::Lend::Lent(parts) => {
                drop(parts);
                None
            }
            wz_runtime_coop::sync::Lend::Empty => None,
        };
        Self { change }
    }

    /// Put the parts `make` makes in `site`, the face's send place, letting go of the ones it
    /// held, under the session's lock: by a try, and owed when the try finds the place held, as
    /// [`Self::empty`] is. The parts are made first, as a value the owed change keeps.
    #[cfg(feature = "threads")]
    fn fill(site: &DirectSite<L, C>, make: impl FnOnce() -> FaceHeld<DirectParts<L, C>>) -> Self {
        let change = match site.try_hold(make()) {
            Ok(held) => {
                drop(held);
                None
            }
            Err(parts) => Some(Some(parts)),
        };
        Self { change }
    }

    /// Whether a change of the place is owed: what a quiet face's judge reads, and a test's hook.
    #[cfg(all(
        feature = "threads",
        any(feature = "listen", feature = "group", all(test, feature = "std"))
    ))]
    pub(super) fn is_owed(&self) -> bool {
        self.change.is_some()
    }

    /// Owe `later`, the change a later step of the same hold made of the place, in place of this
    /// one: the later change stands for the earlier, and parts the earlier owed and never put in
    /// the place go. Out of line: the drop of the parts the earlier change owed is one body, not a
    /// copy at each step that owes a change. Where no other thread holds the place nothing is
    /// owed, and the replace is a write.
    #[cfg_attr(feature = "threads", inline(never))]
    pub(super) fn owe(&mut self, later: Self) {
        *self = later;
    }

    /// Carry out the change owed of `site`, the face's send place, with the session's lock let go
    /// of and the face's read slot held: the place taken, waiting for a send that holds it.
    #[cfg(feature = "threads")]
    pub(super) fn pay(self, site: &DirectSite<L, C>) {
        match self.change {
            None => {}
            Some(None) => drop(site.take()),
            Some(Some(parts)) => drop(site.hold(parts)),
        }
    }

    /// Nothing is owed where no other thread holds the place.
    #[cfg(not(feature = "threads"))]
    pub(super) fn pay(self, _site: &DirectSite<L, C>) {}

    /// Leave the change unpaid, the session closed: no read pays from here on, so what was owed to
    /// the place goes with this value and the parts the place holds go with the face.
    pub(super) fn forgo(self) {}
}

/// Keep in the record of the face at `at` why `endpoint` came to no link
/// ([`EndpointAt::Unnamed`] for a refusal no endpoint names), `why`: what the session ends with
/// when the face's life ends it. Out of line and cold: each way the life gives up on an endpoint
/// keeps its refusal here.
#[cold]
#[inline(never)]
fn keep_refusal<L: CoopLinks + 'static, C: ClockSource + 'static>(
    half: &mut EngineHalf<L, C>,
    session: &mut SessionState<FaceRec<C, L>>,
    at: usize,
    endpoint: EndpointAt,
    why: Refusal,
) {
    if let Some(record) = half.transport.links.face_mut(&mut session.faces, at) {
        record.refusal = Some(TransportRefusal::unreachable(endpoint, why));
    }
}

/// The row's read column goes with the row: its pump, where one is written, before the row's send
/// place and the room the link's actions lie in, as the read lets go of a link.
impl<L: CoopLinks + 'static, C: ClockSource + 'static> Drop for DirectFace<L, C> {
    fn drop(&mut self) {
        drop_receive(&mut <CoopForm as LockForm>::get_mut(&mut self.slot).0);
    }
}

/// What a look at a face's life reads of its link and its dial, under the session's lock: the life's
/// reads of the face's record, which reach nothing of the face's read slot.
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> DirectFace<L, C> {
    /// What the link brings to its life at this look, at `now_us`: a handshake completed, a pump
    /// that ended or was asked to, a dial the network answered, or only the time. With `listen`
    /// the dial role's face reads the node its link reached too (`Self::read_node`), and a dial an
    /// attach began has its life looked at in this turn (`Self::wake_for_record_dial`). A face
    /// that holds no link and no dial reads the departure of the one it lost (`Self::departure_of`).
    fn next_input(&self, core: &mut Core<L, C>, now_us: u64) -> LinkInput {
        let end = &self.end;
        // The face's record holds the link exactly while its parts hold the pump. The life reads
        // it: its establishment off the wire, its end off the flags the read and the link's end
        // share.
        let at = self.at();
        let read = core.session.faces.place(at).and_then(|place| {
            let wire = place.face.link.wire()?;
            Some(
                place
                    .row
                    .life
                    .read_link(now_us, || wire.established(), || end.over()),
            )
        });
        if let Some(read) = read {
            #[cfg(feature = "listen")]
            return self.read_node(core, read.input, read.over);
            #[cfg(not(feature = "listen"))]
            return read.input;
        }
        match self.take_dial_answer(&mut core.engine, &mut core.session) {
            Some(input) => input,
            #[cfg(feature = "listen")]
            None => {
                self.wake_for_record_dial(core);
                #[cfg(feature = "connectivity")]
                let input = Self::departure_of(core, at);
                #[cfg(not(feature = "connectivity"))]
                let input = LinkInput::Tick;
                self.read_node(core, input, false)
            }
            #[cfg(all(not(feature = "listen"), feature = "connectivity"))]
            None => Self::departure_of(core, at),
            // No departure is held, so a face with no link and no dial reads only the time.
            #[cfg(not(any(feature = "listen", feature = "connectivity")))]
            None => LinkInput::Tick,
        }
    }

    /// What the face at `at`, holding no link and no dial, reads of the departure of the link it
    /// lost, which the dial role's face waits for before it dials again.
    #[cfg(feature = "connectivity")]
    #[inline]
    fn departure_of(core: &Core<L, C>, at: usize) -> LinkInput {
        core.session
            .faces
            .place(at)
            .map_or(LinkInput::Tick, |place| {
                place.face.read_departure(place.row, place.told)
            })
    }

    /// What the node the face reached makes of `input`, read off its link (`over` once its
    /// handshake is over): a handshake over at a node another face holds stands the face by for
    /// it, and a face that stands by dials again once no face holds the node, as the round's read
    /// of a face reads it (`LinkSupervisor::read_dial_node`). A taken face's input is as it came.
    #[cfg(feature = "listen")]
    fn read_node(&self, core: &mut Core<L, C>, input: LinkInput, over: bool) -> LinkInput {
        let at = self.at();
        let Some((id, phase)) = core
            .session
            .faces
            .place(at)
            .map(|place| (place.row.id, place.row.life.phase()))
        else {
            return input;
        };
        core.engine
            .transport
            .links
            .read_dial_node(&core.session.faces, at, id, phase, input, over)
    }

    /// Have the face's life looked at in this turn when its record holds a dial the row keeps no
    /// time for, or its life waits to dial again with no time kept: one an attach or the endpoints
    /// dialled besides the dial role's began (`CoopEngine::attach_face`, `Core::dial_added`),
    /// holding the session's lock and not the face's read slot, so only a look here notes when
    /// the dial or the wait is next looked at. A dial a look began has that time from the look
    /// that began it.
    #[cfg(feature = "listen")]
    fn wake_for_record_dial(&self, core: &Core<L, C>) {
        let due = &self.read.due;
        let dialing = core
            .session
            .faces
            .face(self.at())
            .is_some_and(|record| matches!(record.link, Link::Dialing(_)));
        let waits = || {
            core.session
                .faces
                .get(self.at())
                .is_some_and(|place| matches!(place.row.life.phase(), LinkPhase::Backoff { .. }))
        };
        if due.life_us() == u64::MAX && (dialing || waits()) {
            due.set_life_us(0);
        }
    }

    /// Dial the session's endpoint at `row` for the face, as the life asked: what the dial came to
    /// at once. The dial lies in the face's row of the dials, as every dial under way does, and is
    /// asked there.
    fn dial_row(
        &self,
        half: &mut EngineHalf<L, C>,
        session: &mut SessionState<FaceRec<C, L>>,
        row: usize,
    ) -> LinkInput {
        let at = self.at();
        let transport = &half.transport;
        let begun = match transport.begin_dial(transport.endpoints.dial_text(row)) {
            Ok(begun) => begun,
            Err(why) => {
                keep_refusal(half, session, at, EndpointAt::Dial(row), why);
                return LinkInput::DialRefused;
            }
        };
        half.transport
            .links
            .put_dial(&mut session.faces, at, Dial::begun(begun));
        self.take_dial_answer(half, session)
            .unwrap_or(LinkInput::DialPending)
    }

    /// Ask the dial under way in the face's record once over the session's links: what its answer
    /// makes of it, the link kept or why the network refused it, or `None` while the network has
    /// not answered (or no dial is under way). A dial that answered has handed out all it held for
    /// its link, so it is let go of before the link is opened. Out of line and cold: a dial begun
    /// and a dial under way at a look at the life take their answer in this one body, so the
    /// answer's handling is held once, and no look once a link is made reaches it.
    #[cold]
    #[inline(never)]
    fn take_dial_answer(
        &self,
        half: &mut EngineHalf<L, C>,
        session: &mut SessionState<FaceRec<C, L>>,
    ) -> Option<LinkInput> {
        let at = self.at();
        let (answer, endpoint) = half
            .transport
            .links
            .answer_face_dial(&mut session.faces, at)?;
        Some(match answer {
            // The made link waits in the face's record for its handshake.
            Ok(opened) => {
                if let Some(record) = half.transport.links.face_mut(&mut session.faces, at) {
                    record.opened = Some((opened, endpoint.into_named()));
                }
                LinkInput::DialMade
            }
            Err(refused) => {
                keep_refusal(
                    half,
                    session,
                    at,
                    EndpointAt::from(&endpoint),
                    Refusal::Link(refused),
                );
                LinkInput::DialRefused
            }
        })
    }
}

/// The face of a session whose read steps the one link itself: the link's session and what its
/// life is carried out with (`RowRead`), behind the form's lock, which a read holds while it
/// steps the pump; and what the link's end shares with the read.
pub(super) struct DirectFace<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The face's row in the session's table of faces, which its life and its link lie at: fixed
    /// at the open, so it is read with no hold of the face.
    row: usize,
    slot: StateLock<Confined<RowRead<L, C>>>,
    /// The hold of `site` the program keeps across its calls (`CoopEngine::keep_transmit`).
    /// Declared before `site`, so a hold still kept as the face drops goes before the place.
    #[cfg(wz_transmit_hold)]
    transmit: TransmitKept<L, C>,
    /// The link's send part, apart from the session's state and from the receive part: every send
    /// holds it, from any thread, and the session's record of the face holds a handle on it
    /// (`DirectWire`).
    site: DirectSite<L, C>,
    end: EndFlags,
    /// Whether the actions of the last link placed in the row are still held by the parts that
    /// carry them, wherever those are (`PlacedActions`): what a placement reads to tell whether
    /// it may place the made link's now. Declared after `site`, so the row drops the parts its
    /// place holds before it.
    #[cfg(feature = "threads")]
    actions_placed: AtomicBool,
    /// Where the actions of the link placed in the row lie, with the two halves they hold, from
    /// its placing until the parts that hold its wire go (`PlacedActions`): the row holds them,
    /// so a link made after the open takes no cell of the session's table for them.
    actions: ActionsRoom<L, C>,
    /// The hold of `site` an operation keeps while it runs (`CoopEngine::hold_faces`).
    #[cfg(wz_face_places)]
    kept: KeptSend<L, C>,
    /// The number of the last take of a publish that found the face's link up
    /// (`CoopEngine::mark_faces_up`), and zero from the moment the face's place is given a link:
    /// a publish sends its leg to the face only while this is its own take's number or a later
    /// one, read with the face's place held, so a link the place was given after the take, not up
    /// at it, is sent nothing. The faces a publish goes to are this column of the face table, as
    /// the faces an operation holds are (`KeptSend`), with no list of its own. Written under the
    /// session's lock; read with no order of its own, since the take that wrote a publish's number
    /// is the reading thread's own, and the place's hold orders a link's placing, and the zero
    /// written before it, ahead of the reading.
    #[cfg(wz_face_places)]
    up_at_take: AtomicU64,
    /// The face's legs of the operations' plans, and the tickets that order the face's writers
    /// (`plan::FaceLegs`): a column of the face table, so a plan keeps no list of its faces.
    #[cfg(wz_plans)]
    legs: super::plan::FaceLegs,
    /// The read half of the face's row: when the face is next due, written by the holder of its
    /// read slot, and where the table holds rows past the dial role's the marks a walk of the
    /// rows reads, each read with no lock: a read of several faces waits for the earliest of them
    /// and passes over a row that holds no face or rests, without holding the faces' slots.
    read: ReadHalf,
    /// The word the row's link keeps its lease and keep-alive due in, lent to the link as it is
    /// placed (`CoopEngine::place_link_session`, `wz_session_core::due_word`): the row owns it, as
    /// the table outlives each link it holds, so a read's wait reads it with nothing of the link
    /// held. Read only while the row's link is established, so what a link let go of left in it
    /// ends no wait.
    #[cfg(any(feature = "listen", feature = "group"))]
    due_word: RowWord,
    /// The gate every send of the face's link resolves the link through (`FaceGate`): in the face,
    /// which stays where it lies for the engine's life. Declared last, so it is dropped after
    /// every part of the face whose drop may resolve a handle on it (the slot's, the send
    /// place's).
    gate: FaceGate,
}

/// A group's row as the group's replies reach its send place (`group::RowReplies`): the group's
/// send part the place holds (`RowTx::Group`), lent by a try of the place or with it waited for.
#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + 'static>
    super::group::GroupRowPlace<SinkOf<L>, C, GroupOf<L>> for DirectFace<L, C>
{
    fn try_tx(&self, f: &mut dyn FnMut(&GroupTxOf<L, C>)) -> bool {
        let lent = self.site.try_lend(|parts| {
            // SAFETY: the send reaches the send part only as a shared borrow of the lend, which
            // ends before it, and puts nothing into the parts.
            let Some(group) = unsafe { parts.parts_mut() }.tx().group() else {
                return false;
            };
            f(group);
            true
        });
        matches!(lent, Lend::Lent(true))
    }

    fn hold_tx(&self, f: &mut dyn FnMut(&GroupTxOf<L, C>)) -> bool {
        // SAFETY: as in `Self::try_tx`: the hold reaches the send part shared, for this call alone.
        let Some(mut send) = (unsafe { self.site.hold_send() }) else {
            return false;
        };
        let Some(group) = send.tx().and_then(|tx| tx.group()) else {
            return false;
        };
        f(group);
        true
    }
}

#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + 'static> DirectFace<L, C> {
    /// Hold the group's row's send place, waiting for whatever holds it now: `None` while the
    /// place holds no parts. Taken before the session's lock, as every send on the row takes them.
    pub(super) fn group_place(&self) -> Option<GroupRowHold<'_, L, C>> {
        // SAFETY: the hold reaches the group's send part only shared, through
        // `GroupRowHold::tx`, and puts nothing into the parts.
        let send = unsafe { self.site.hold_send() }?;
        Some(GroupRowHold { send })
    }
}

/// A word of a face row's read half (`ReadHalf`): an atomic where the read task and the program's
/// reads load it from several threads, and a cell where one thread makes every read.
#[cfg(feature = "threads")]
pub(super) struct ReadAtomic(AtomicU64);
#[cfg(feature = "threads")]
type ReadWord = ReadAtomic;
#[cfg(not(feature = "threads"))]
type ReadWord = core::cell::Cell<u64>;

#[cfg(feature = "threads")]
impl wz_session_core::runtime_cell::WordCell for ReadAtomic {
    #[inline]
    fn new(value: u64) -> Self {
        Self(AtomicU64::new(value))
    }

    #[inline]
    fn load(&self, order: Ordering) -> u64 {
        self.0.load(order)
    }

    #[inline]
    fn store(&self, value: u64, order: Ordering) {
        self.0.store(value, order);
    }

    #[inline]
    fn fetch_add(&self, value: u64, order: Ordering) -> u64 {
        self.0.fetch_add(value, order)
    }

    #[inline]
    fn fetch_sub(&self, value: u64, order: Ordering) -> u64 {
        self.0.fetch_sub(value, order)
    }

    #[inline]
    fn compare_exchange(
        &self,
        current: u64,
        new: u64,
        success: Ordering,
        failure: Ordering,
    ) -> Result<u64, u64> {
        self.0.compare_exchange(current, new, success, failure)
    }
}

/// The read half of a face's row (`wz_session_core::face_read`), each column one owner's word that
/// every reader loads with no lock.
///
/// - `due`: when the face is next due by its life or its pump, written by the holder of the
///   face's read slot (`DirectFace::drop_pump`, `CoopEngine::pump_turn`). The one face's read holds its slot across its wait and
///   reads it there; a read of several faces waits for the earliest of the rows' with none held.
/// - `marks`, where the table holds rows past the dial role's: whether the row holds a face, so a
///   read turns it (set as the row is given a link taken off a port or a dial attached beside the
///   dial role's, cleared as that face goes; the dial role's row holds its face for the table's
///   life), or a group's session, which a read steps where its walk reaches the row (marked at the
///   group's join for the table's life, `PumpRows::hold_group`); whether the face rests, with
///   nothing a look would move (no pump, no dial and no opened link, a life idle or closed with no
///   wake, no chain in its Router), so a read passes it over while it turns another and a
///   publish's walk tries no leg on it (a row past the dial role's rests from its making, and is
///   woken where its slot is given a link and where it is given a face); and until when the face's
///   last look found it quiet (`CoopEngine::quiet_until`), so a read steps it with no look until
///   then (`CoopEngine::row_turn`). The kind and the rest are written under the session's lock,
///   outside the slot, as an attach holds that lock and not the face's slot; the quiet mark by
///   the look and cleared by a step that ended the link or staged a chain, each with the slot
///   held.
pub(super) struct ReadHalf {
    due: FaceDue<ReadWord>,
    #[cfg(any(feature = "listen", feature = "group"))]
    marks: FaceMarks<ReadWord>,
}

// SAFETY: without `threads` the words are cells, and every reader and writer of them runs on the one
// thread that steps the session: no read task starts, and a program that calls one session from
// two threads orders those calls itself (the crate's `threads` feature).
#[cfg(not(feature = "threads"))]
unsafe impl Sync for ReadHalf {}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> DirectFace<L, C> {
    /// The face's row in the session's table of faces. The face table's first, a constant, where
    /// the dial role's face is the only face: every look of the face's life and link up in the
    /// table is then made at a place the build knows.
    #[inline(always)]
    fn at(&self) -> usize {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.row
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            debug_assert_eq!(
                self.row, 0,
                "the dial role's face lies at the table's first row"
            );
            0
        }
    }

    /// The face's read slot, the first of a session's locks (`HoldRank::ReadSlot`), held until
    /// the guard drops and waited for while another holds it: a debug build fails the take before
    /// its wait where the calling thread holds the face's send place or the session's lock.
    #[inline]
    fn hold_slot(&self) -> RankedGuard<'_, Confined<RowRead<L, C>>> {
        lock_ranked(&self.slot, HoldRank::ReadSlot)
    }

    /// The face's read slot, held until the guard drops; `None`, without waiting, while another
    /// holds it. Made under any of the session's locks.
    #[inline]
    fn try_slot(&self) -> Option<RankedGuard<'_, Confined<RowRead<L, C>>>> {
        try_lock_ranked(&self.slot, HoldRank::ReadSlot)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> DirectFace<L, C> {
    /// The id of the face whose row this is: read off the face's record, or, where the dial
    /// role's face is the only face, that face's own, which the build knows.
    fn face_id(&self, session: &SessionState<FaceRec<C, L>>) -> Option<FaceId> {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            session.faces.get(self.at()).map(|place| place.row.id)
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            debug_assert!(
                session
                    .faces
                    .get(0)
                    .is_some_and(|place| place.row.id == DIAL_FACE),
                "the dial role's face keeps its row and its id"
            );
            Some(DIAL_FACE)
        }
    }

    /// The face of the face table's row `row` of a session, whose Router is `router`, lent
    /// through the face's own cell, with no link yet, made in `at` with its lock.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The face is not moved from `at` until it is dropped there.
    unsafe fn init_at(at: NonNull<Self>, row: usize, router: SessionReassembly) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            <CoopForm as LockForm>::init_at(
                NonNull::new_unchecked(addr_of_mut!((*at).slot)),
                |slot| slot.write(Confined(FaceRead::new(LinkRx::new(router), None))),
            );
            addr_of_mut!((*at).gate).write(FaceGate(RowGate::empty()));
            addr_of_mut!((*at).row).write(row);
            addr_of_mut!((*at).site).write(FaceSite::empty());
            #[cfg(wz_transmit_hold)]
            addr_of_mut!((*at).transmit).write(TransmitKept::new());
            addr_of_mut!((*at).end).write(EndFlags::default());
            #[cfg(feature = "threads")]
            addr_of_mut!((*at).actions_placed).write(AtomicBool::new(false));
            addr_of_mut!((*at).actions).write(ActionsRoom(core::cell::UnsafeCell::new(
                MaybeUninit::uninit(),
            )));
            // The dial role's row holds its face for the table's life; a row past it holds none
            // and rests from its making.
            addr_of_mut!((*at).read).write(ReadHalf {
                due: FaceDue::never(),
                #[cfg(any(feature = "listen", feature = "group"))]
                marks: FaceMarks::new(
                    if row == 0 {
                        RowKind::Face
                    } else {
                        RowKind::Free
                    },
                    row != 0,
                ),
            });
            #[cfg(wz_face_places)]
            {
                addr_of_mut!((*at).kept).write(KeptSend::new());
                addr_of_mut!((*at).up_at_take).write(AtomicU64::new(0));
            }
            #[cfg(wz_plans)]
            super::plan::FaceLegs::init_at(addr_of_mut!((*at).legs));
            #[cfg(any(feature = "listen", feature = "group"))]
            {
                addr_of_mut!((*at).due_word).write(RowWord(
                    <LinkWord as wz_session_core::runtime_cell::WordCell>::new(
                        wz_session_core::due_word::NO_DUE,
                    ),
                ));
            }
        }
    }

    /// Whether the take of a publish numbered `take`, or one after it, found the face's link up
    /// (`Self::up_at_take`): whether the publish sends the face its leg.
    #[cfg(wz_face_places)]
    #[inline(always)]
    fn up_since(&self, take: u64) -> bool {
        self.up_at_take.load(Ordering::Relaxed) >= take
    }

    /// When a read's wait for the face is to end, on the session's clock in microseconds: the due
    /// of the row's read half (`ReadHalf::due`), or its link's due word (`Self::due_word`) where
    /// that is earlier and the link is established. `epoch_us`: the reading the links'
    /// milliseconds count from.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn wait_due_us(&self, epoch_us: u64) -> u64 {
        let due_us = self.read.due.earliest_us();
        if !<LinkWord as RowWordRead>::UNLOCKED {
            return due_us;
        }
        due_us.min(self.word_due_us(epoch_us))
    }

    /// When the row's link's due word says the link is next due, in microseconds from
    /// `epoch_us`, `u64::MAX` while the link is not established: what a link let go of left in
    /// the word ends no wait. A cell word (`RowWordRead::UNLOCKED` false) is read under the
    /// session's lock alone.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn word_due_us(&self, epoch_us: u64) -> u64 {
        if !self.site.facts().read().established {
            return u64::MAX;
        }
        let due_ms = wz_session_core::due_word::wait_due_ms(&self.due_word.0);
        epoch_us.saturating_add(due_ms.saturating_mul(1000))
    }

    /// The end a wire of the face's link holds.
    fn end_handle(&self) -> DirectEnd {
        DirectEnd {
            flags: NonNull::from(&self.end),
        }
    }

    /// Let go of the link's receive half with the face owned whole, and leave the group whose
    /// session the row holds: the engine's drop. The parts in the face's place stay until the
    /// face's own drop, after the session's end of its links, which closes the link through them
    /// and retires what its session counted through its actions.
    pub(super) fn let_go_owned(&mut self) {
        // Owned whole, the face's slot is free: the take finds no holder, and lends the slot's
        // holder the row whose words it writes.
        let face = &*self;
        let mut held = face.hold_slot();
        let slot = &mut held.0;
        face.let_go_receive(slot);
        #[cfg(feature = "group")]
        slot.rx_mut().leave_group(face.group_place());
    }
}

/// The rows of the read slots' table, where they lie. Where the build takes no face beside the dial
/// role's, its one row lies inline in the engine's place, so a reach of it is a constant offset of
/// that place and every bound and index of the table a constant. Where the session has a place past
/// the dial role's (`crate::arena::TAKES_FACES`), the rows are lent from the session's arena at the
/// open, one for each place of the face table, the dial role's the first of them
/// (`crate::arena::ArenaPlan::lay_direct_faces`): a port's connection or an attach takes a row past
/// it, and a group's row holds the group's session (`CoopEngine::row_turn`).
#[cfg(not(any(feature = "listen", feature = "group")))]
pub(super) type FaceSlots<L, C> = [DirectFace<L, C>; 1];
#[cfg(all(any(feature = "listen", feature = "group"), not(wz_on_use)))]
pub(super) type FaceSlots<L, C> =
    wz_runtime_coop::once_rows::LentOnceRows<DirectFace<L, C>, { crate::arena::MAX_FACE_SETS }>;
/// Where the session's tables take their memory on use, a row for each place of the face table is
/// counted at the open and the dial role's alone is made then (`count_face_rows`): each other
/// row's face is made in an allocation of its own at its place's first face or at its group's join
/// (`make_face_row`) and kept where it lies for the session's life, so no row lies in the arena
/// and a place no face ever took takes no memory for its row.
#[cfg(all(any(feature = "listen", feature = "group"), wz_on_use))]
pub(super) type FaceSlots<L, C> = OnceRows<DirectFace<L, C>, { crate::arena::MAX_FACE_SETS }>;

/// Every face the read steps itself, the pump's rows of the session's faces in the order of the
/// face table's places (`wz_runtime_coop::pump_rows`): the dial role's first, held for the
/// table's life, and, where the session has places past it, one for each of them
/// (`FaceSlots`). Each face has its own read slot, Router and send place, so a face's read and its
/// sends never wait on another face's; and none moves, so the session's record of a face reaches
/// its place by a handle.
pub(super) type DirectRows<L, C> = PumpRows<FaceSlots<L, C>>;

/// The bytes of one row of the table of faces, by field, for the row to be made smaller where it
/// is largest: every place of the face table holds one, laid out at the open. Read with
/// `--ignored --nocapture`.
#[cfg(all(test, feature = "std", any(feature = "listen", feature = "group")))]
#[test]
#[ignore = "a measurement: prints the fields of a face's row"]
fn print_the_fields_of_a_face_row() {
    use core::mem::{offset_of, size_of};
    type Row = DirectFace<crate::tests::PosixLinks, wz_runtime_posix::PosixClock>;
    let mut fields = std::vec![
        ("row", offset_of!(Row, row)),
        ("slot (read half)", offset_of!(Row, slot)),
        ("site (send part)", offset_of!(Row, site)),
        ("end", offset_of!(Row, end)),
        ("actions", offset_of!(Row, actions)),
        ("read", offset_of!(Row, read)),
        ("gate", offset_of!(Row, gate)),
    ];
    #[cfg(feature = "threads")]
    fields.push(("actions_placed", offset_of!(Row, actions_placed)));
    #[cfg(wz_face_places)]
    fields.extend([
        ("kept", offset_of!(Row, kept)),
        ("up_at_take", offset_of!(Row, up_at_take)),
    ]);
    #[cfg(wz_plans)]
    fields.push(("legs (plans)", offset_of!(Row, legs)));
    fields.push(("due_word", offset_of!(Row, due_word)));
    fields.sort_by_key(|(_, at)| *at);
    let total = size_of::<Row>();
    std::println!("face row: {total} B");
    for (index, (name, at)) in fields.iter().enumerate() {
        let end = fields.get(index + 1).map_or(total, |(_, next)| *next);
        std::println!("{name:<24} at {at:>6} {:>7} B", end - at);
    }
    assert!(fields.iter().all(|(_, at)| *at < total));
}

/// A walk of the rows reads a face's marks off its read half.
#[cfg(any(feature = "listen", feature = "group"))]
impl<L: CoopLinks + 'static, C: ClockSource + 'static> RowMarks for DirectFace<L, C> {
    type Word = ReadWord;

    #[inline(always)]
    fn marks(&self) -> &FaceMarks<ReadWord> {
        &self.read.marks
    }
}

/// The rows of the table, `rows` of them lent from `arena` and one at least, the dial role's alone
/// made: its face in the row `0`, with a Router of its own under `policy`, staging its chains as
/// `chains` says. Each other row's face is made where its row lies at its place's first face or
/// its group's join (`make_face_row`), so the open writes no row but the dial role's and a page
/// of rows no face took stays unwritten. Refused past what the arena has left.
#[cfg(all(any(feature = "listen", feature = "group"), not(wz_on_use)))]
pub(super) fn lend_face_rows<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    arena: &mut Arena,
    rows: usize,
    policy: &SessionPolicy,
    chains: &ChainSource,
) -> Result<FaceSlots<L, C>, LendRefused> {
    // The first row is the dial role's, which every table holds (`PumpRows::dial`).
    let table = FaceSlots::<L, C>::lent(arena, rows.max(1))?;
    let router = chain_router(policy, chains);
    // SAFETY: `init_at` leaves a whole face in the row it is handed, which the table keeps where
    // it lies until it is dropped; no other make runs at the open.
    let dial = unsafe { table.made(0, |place| DirectFace::<L, C>::init_at(place, 0, router)) };
    debug_assert!(
        dial.is_some(),
        "a table of one row at least holds the dial role's"
    );
    Ok(table)
}

/// The rows of the table where the session's tables take their memory on use, `rows` of them and
/// one at least, the dial role's alone made: its face in the row `0`, with a Router of its own
/// under `policy`, staging its chains as `chains` says. Each other row's face is made at its
/// place's first face or its group's join (`make_face_row`). Refused when the allocator has no
/// room for the rows or for the dial role's face.
#[cfg(all(any(feature = "listen", feature = "group"), wz_on_use))]
pub(super) fn count_face_rows<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    rows: usize,
    policy: &SessionPolicy,
    chains: &ChainSource,
) -> Result<FaceSlots<L, C>, ArenaRefused> {
    // The first row is the dial role's, which every table holds (`PumpRows::dial`).
    let table = OnceRows::counted(rows.max(1))?;
    let router = chain_router(policy, chains);
    // SAFETY: `init_at` leaves a whole face in the allocation the row hands it, which the row
    // keeps where it lies until the table is dropped.
    let dial = unsafe { table.made(0, |place| DirectFace::<L, C>::init_at(place, 0, router)) };
    if dial.is_none() {
        return Err(ArenaRefused::NoMemory {
            bytes: core::mem::size_of::<DirectFace<L, C>>(),
        });
    }
    Ok(table)
}

/// The face of the face table's row `at` of `rows`, made where the row holds none yet: where its
/// row lies in the session's arena, or, where the tables take their memory on use, in an
/// allocation of its own; with the Router `router` makes, kept where it lies for every face of its
/// place after. The dial role's row is made at the open (`lend_face_rows`, `count_face_rows`).
/// `None` past the rows the open lent or counted, or when the allocator has no room for the face,
/// which a face's take answers as a face past `max_faces` and a group's join as memory the open
/// cannot be given. Asked under the session's lock, where a face or a group is given its row, so
/// no two makes run at once.
#[cfg(any(feature = "listen", feature = "group"))]
fn make_face_row<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    rows: &DirectRows<L, C>,
    at: usize,
    router: impl FnOnce() -> SessionReassembly,
) -> Option<&DirectFace<L, C>> {
    // SAFETY: `init_at` leaves a whole face where the row hands it, kept there until the table is
    // dropped; the session's lock lets one make run at a time.
    unsafe {
        rows.store().made(at, |place| {
            DirectFace::<L, C>::init_at(place, at, router());
        })
    }
}

/// The faces, made in `at`: the dial role's with `router` where its row lies inline, or the rows
/// `rows` the open lent or counted (`lend_face_rows`, `count_face_rows`).
///
/// # Safety
/// `at` is valid for writes of the table and aligned for it, and what it held is overwritten
/// without being dropped. The faces are not moved from `at` until they are dropped there.
pub(super) unsafe fn init_face_rows<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    at: NonNull<DirectRows<L, C>>,
    #[cfg(not(any(feature = "listen", feature = "group")))] router: SessionReassembly,
    #[cfg(any(feature = "listen", feature = "group"))] rows: FaceSlots<L, C>,
) {
    // SAFETY: `at` is valid for writes of the table that stays there (the caller's contract);
    // the dial role's row is the first of the rows written, made with them: inline, an array of
    // one face laid out as the face; lent, each pushed whole (`lend_face_rows`); on use, the first
    // made at the count (`count_face_rows`).
    unsafe {
        PumpRows::init_at(at, |store| {
            #[cfg(not(any(feature = "listen", feature = "group")))]
            DirectFace::init_at(store.cast::<DirectFace<L, C>>(), 0, router);
            #[cfg(any(feature = "listen", feature = "group"))]
            store.as_ptr().write(rows);
        });
    }
}

#[cfg(any(feature = "listen", feature = "group"))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Core<L, C> {
    /// The Router of a face past the dial role's, over the session's chain buffers, made where the
    /// face's read slot is made at its place's first face or its group's join
    /// (`make_face_row`).
    pub(super) fn face_router(&self) -> SessionReassembly {
        chain_router(&self.engine.policy, &self.engine.face_chains)
    }
}

/// The first term of a look's judgment of a face's quiet that the face failed
/// (`CoopEngine::quiet_until`): what keeps the face from being read with no look until its
/// quiet deadline, which a test counts at each look (`Takes::not_quiet`).
#[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotQuiet {
    /// The session ended at the look.
    Ended,
    /// The look brought the link up, owed the replay's first turn.
    BroughtUp,
    /// A periodic job is due by the look's reading.
    JobsDue,
    /// A change of the face's send place is owed (`SiteDebt::pay`).
    PlaceOwed,
    /// A lost link's tokens are to be retracted.
    Retracting,
    /// The face's link is not up, or gives no wait of its own.
    LinkNotUp,
    /// A link a dial made is held, not yet placed.
    Opened,
    /// The link's end is over.
    Over,
    /// A chain is staged in the face's Router.
    ChainStaged,
    /// The link's session is not established.
    NotEstablished,
    /// The bookkeeping is owed whatever the time.
    LedgerOwed,
    /// The bookkeeping's due time came.
    LedgerDue,
    /// A count the bookkeeping follows moved.
    CountsMoved,
}

#[cfg(all(test, feature = "threads", any(feature = "listen", feature = "group")))]
impl NotQuiet {
    /// Every term, in the order of the judgment.
    pub(crate) const ALL: [Self; 13] = [
        Self::Ended,
        Self::BroughtUp,
        Self::JobsDue,
        Self::PlaceOwed,
        Self::Retracting,
        Self::LinkNotUp,
        Self::Opened,
        Self::Over,
        Self::ChainStaged,
        Self::NotEstablished,
        Self::LedgerOwed,
        Self::LedgerDue,
        Self::CountsMoved,
    ];
}

/// What a read's turn of a face came to (`CoopEngine::row_turn`).
enum FaceStep {
    /// Stepped with no look, its look not due: the face's own entry of the wait, which a kept
    /// wait is made on again (`PassSteps::own`).
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    Quiet(Option<wz_runtime_coop::session_drive::WaitOn>),
    /// Looked at, as the look came to: what it came to is in the turn the step was handed.
    Looked,
}

/// What a read's walk of the rows carries from row to row (`CoopEngine::row_turn`).
struct RowWalk<'w> {
    /// What the read's wait found, until the first look of a face tells it, where no take of the
    /// session's lock told it.
    untold: Option<&'w IdleWait>,
    /// The reading of the clock of the last face the walk looked at, which a group's row past it
    /// is turned at; `None` before any face was, where the group's turn reads the clock itself.
    #[cfg(feature = "group")]
    read_us: Option<u64>,
    /// The time the read's wait made no wait for, which the first group whose receive waits takes
    /// (`super::group::read_awaited`).
    #[cfg(feature = "group")]
    awaited_us: Option<u64>,
    /// How many datagrams a group's step reads at most, as the look before the step read it.
    #[cfg(feature = "group")]
    most: core::num::NonZeroUsize,
}

impl<'w> RowWalk<'w> {
    /// A walk that looked at no face yet, `untold` what its wait found and no take told, and
    /// `awaited_us` left to its groups by the read's wait.
    const fn new(
        untold: Option<&'w IdleWait>,
        #[cfg(feature = "group")] awaited_us: Option<u64>,
    ) -> Self {
        Self {
            untold,
            #[cfg(feature = "group")]
            read_us: None,
            #[cfg(feature = "group")]
            awaited_us,
            #[cfg(feature = "group")]
            most: core::num::NonZeroUsize::MIN,
        }
    }
}

/// What a row's step came to, for the turn's second look (`CoopEngine::row_turn`).
enum RowStep {
    /// Nothing a second look reads: a face whose step left its life not due and its session as it
    /// was, or the step not made (a face whose look ended the session, a group whose row holds no
    /// running session).
    Still,
    /// A face's step that moved its link: its life due, or its session established.
    Moved,
    /// A group's step, whether its session ended at it: every group step is looked at again.
    #[cfg(feature = "group")]
    Group(bool),
}

/// What a look at the link's life came to, under the session's lock.
struct LinkTurn {
    /// Whether a link lost at the look left tokens its peer declared to retract
    /// (`CoopEngine::hand_lost_tokens`).
    #[cfg(feature = "liveliness")]
    retracts: bool,
    /// The look's reading of the session's clock, in microseconds.
    now_us: u64,
    /// The same instant on the epoch the link's session measures on.
    now_ms: u64,
    /// When a periodic job is due by the look's reading.
    jobs_due_ms: Option<u64>,
    /// Whether the look owes the link that is up a turn of its replay (`CoopEngine::turn_replay`).
    replays: bool,
    /// Whether the look brought the link up (`Takes::brought_up`), and, once its turn carried it
    /// out (`CoopEngine::carry_look`), the link stands past its replay's first turn: what the open
    /// returns at.
    brought_up: bool,
    /// Why the session ended at this look, where it did: what the open answers, the reason the
    /// last endpoint came to no link.
    end: Option<OpenError>,
    /// Whether a port is to be asked for a connection once the faces were turned
    /// (`CoopEngine::accept_links`).
    #[cfg(feature = "listen")]
    accepts: bool,
    /// Whether the dial role's face settled with endpoints besides it owed their faces, dialled
    /// once the faces were turned (`CoopEngine::dial_besides`).
    #[cfg(feature = "listen")]
    besides: bool,
    /// Whether the look found the face's life past its open's first walk with no link, where the
    /// session goes on without it (`UnicastLink::open_settled`): what an open that listens
    /// returns at.
    #[cfg(feature = "listen")]
    rested: bool,
}

impl LinkTurn {
    /// A turn no look has come to yet: where a look writes what it came to
    /// (`CoopEngine::look`), so no turn is moved out of the look that made it.
    const UNSET: Self = Self {
        #[cfg(feature = "liveliness")]
        retracts: false,
        now_us: 0,
        now_ms: 0,
        jobs_due_ms: None,
        replays: false,
        brought_up: false,
        end: None,
        #[cfg(feature = "listen")]
        accepts: false,
        #[cfg(feature = "listen")]
        besides: false,
        #[cfg(feature = "listen")]
        rested: false,
    };

    /// Whether an open waits for the dial role's face no more: the look brought its link up, or
    /// its life rests (`Self::rested`).
    fn opens(&self) -> bool {
        #[cfg(feature = "listen")]
        if self.rested {
            return true;
        }
        self.brought_up
    }
}

/// The two halves of the session's state under its lock, each borrowed apart, handed to a call
/// as one (`CoopEngine::place_link_session`): the engine's half and the session's.
struct Halves<'h, L: CoopLinks + 'static, C: ClockSource + 'static> {
    engine: &'h mut EngineHalf<L, C>,
    session: &'h mut SessionState<FaceRec<C, L>>,
}

/// The I/O of the read's look at a face's life (`SessionState::look`, which lends it the session's
/// state at each call): the engine, the face and its read slot, and the engine's half of the
/// session's state, which the look borrows apart from the session's.
struct DirectIo<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static> {
    engine: &'a CoopEngine<L, C>,
    face: &'a DirectFace<L, C>,
    slot: &'a mut RowRead<L, C>,
    /// The change of the face's send place the look owes, which its caller pays once the
    /// session's lock is let go of.
    debt: &'a mut SiteDebt<L, C>,
    half: &'a mut EngineHalf<L, C>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> FaceIo<CoopSession<FaceRec<C, L>>>
    for DirectIo<'_, L, C>
{
    const TAKES_FACES: bool = cfg!(feature = "listen");

    fn now_us(&mut self) -> u64 {
        self.half.now_us()
    }

    /// A dial the life gave up on before the network answered it is its endpoint's refusal for
    /// want of an answer in time, as a build whose links are tasks names it.
    fn give_up_dial(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize, row: usize) {
        if let Some(endpoint) = self
            .half
            .transport
            .links
            .end_dial(&mut state.faces, at, row)
        {
            keep_refusal(
                self.half,
                state,
                at,
                EndpointAt::from(&endpoint),
                Refusal::NoAnswerInTime,
            );
        }
    }

    /// Why the handshake ended is read off its link before the link goes; the record lets go of
    /// the link while the place still holds its parts, so what the link's session counted is read
    /// through the place as it goes.
    fn end_handshake(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize, row: usize) {
        let why = self.half.transport.end_handshake(&state.faces, at);
        keep_refusal(self.half, state, at, EndpointAt::Dial(row), why);
        self.half
            .transport
            .links
            .put_link(&mut state.faces, at, Link::Idle);
        self.debt
            .owe(self.face.drop_recorded_link(state, self.slot));
    }

    fn lose(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize, ends_session: bool) {
        // The lost link's chains end with it: the next link's fragments would be spliced onto
        // them. The face's Router keys its link's chains by no peer (`ChainPeers::LINK_KEYED`),
        // so the empty key names them all, and no zid is read for it.
        let _ended = self.slot.rx_mut().router_mut().abort_peer(&[]);
        if let Some(id) = self.face.face_id(state) {
            // Read off the read's own handle on the link's actions, which the slot lets go of
            // below: the face holds no wire to read it from.
            self.half
                .lose_face_link(state, at, id, end_cause_of(self.slot));
            // A get whose last leg the face held ended with it: the delivery after the read hands
            // it out.
            #[cfg(feature = "query")]
            self.engine.note_ended_gets(state);
        }
        self.debt
            .owe(self.face.drop_recorded_link(state, self.slot));
        if ends_session {
            keep_refusal(self.half, state, at, EndpointAt::Unnamed, Refusal::LinkLost);
        }
    }

    /// What the link says of its peer is read off the read's own handle on its actions, with
    /// nothing of the face's send place lent.
    fn bring_up(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize, now_us: u64) {
        // Under the session's lock `core` holds, so an operation that holds it reads the count as
        // it stands; released for the operation's read before its walk (`CoopEngine::hold_faces`).
        #[cfg(wz_face_places)]
        self.engine.faces_brought_up.fetch_add(1, Ordering::Release);
        if let Some(records) = records_of(self.slot) {
            // The program's open window is the link's too, before its replay is sent: read under
            // the session's lock, which the window's step reads the faces that are up under after
            // writing it (`CoopEngine::batching`).
            if self.engine.batching.load(Ordering::SeqCst) {
                super::batch_link(&*records.actions, BatchStep::Start);
            }
            self.half
                .bring_up_with(state, at, now_us, records.up_facts());
        }
        if let Some(record) = self.half.transport.links.face_mut(&mut state.faces, at) {
            record.brought_up = true;
        }
    }

    /// A face taken beside the dial role's goes with its link: what its place held first, then
    /// its record and its tables. A build that takes no face beside the dial role's takes none
    /// out (`Self::TAKES_FACES`).
    fn take_out(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize) {
        #[cfg(feature = "listen")]
        {
            self.engine.direct.hold_face(at, false);
            // The record lets go of the link first, so what its session counted is retired
            // through the actions before the place's parts drop them.
            self.half
                .transport
                .links
                .put_link(&mut state.faces, at, Link::Idle);
            self.debt.owe(self.face.clear(self.slot));
            self.half.remove_face(state, at);
        }
        #[cfg(not(feature = "listen"))]
        let _ = (state, at);
    }

    fn begin_handshake(
        &mut self,
        state: &mut SessionState<FaceRec<C, L>>,
        _at: usize,
    ) -> LinkInput {
        self.engine
            .begin_handshake(self.face, self.half, state, self.slot, self.debt)
    }

    fn dial(
        &mut self,
        state: &mut SessionState<FaceRec<C, L>>,
        _at: usize,
        row: usize,
    ) -> LinkInput {
        self.face.dial_row(self.half, state, row)
    }

    #[cfg(feature = "connectivity")]
    fn departure(&mut self, state: &mut SessionState<FaceRec<C, L>>, at: usize) -> LinkInput {
        departure_of(state, at)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> CoopEngine<L, C> {
    /// The bytes of the read slot and send place of one face, a row of the table the open lays
    /// out where the table is lent (`crate::arena::ArenaPlan::lay_direct_faces`): the face and
    /// whether it is made.
    #[cfg(all(not(wz_on_use), any(feature = "listen", feature = "group")))]
    pub(crate) const DIRECT_FACE_BYTES: usize = FaceSlots::<L, C>::ROW_BYTES;
    /// See the form of a session that takes faces: the one face's row, laid out by no plan.
    #[cfg(all(not(wz_on_use), not(any(feature = "listen", feature = "group"))))]
    pub(crate) const DIRECT_FACE_BYTES: usize = core::mem::size_of::<DirectFace<L, C>>();

    /// The faces a read turns, in the order of the face table's rows (`PumpRows::faces`): the
    /// dial role's, whose life dials the session's endpoints whether or not it holds a link, then
    /// each past it whose row holds a face; where no row lies past the dial role's, that one.
    #[inline(always)]
    fn turned(&self) -> impl Iterator<Item = &DirectFace<L, C>> {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.direct.faces()
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            self.direct.walked()
        }
    }

    /// A mark for an operation's hold of the faces (`FacesMark`), never `0`, which marks a face
    /// no hold keeps. Holds alive at once have marks of their own: a mark comes round again only
    /// after as many holds as the word counts, and a hold lives for one operation.
    #[cfg(wz_face_places)]
    fn next_mark(&self) -> usize {
        self.hold_marks
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1)
            .max(1)
    }

    /// The number of the next take of a publish that reads which faces are up
    /// (`DirectFace::up_since`): drawn under the session's lock, so the takes are numbered in the
    /// order they hold it, and never zero, which a face given a link holds until a take finds it
    /// up. A word of 64 bits is not spent by any count of puts; were it, the number would stay at
    /// its last, still above the zero of a link placed after a take, where a wrap would read zero.
    #[cfg(wz_face_places)]
    fn next_put(&self) -> u64 {
        self.put_takes
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1)
    }

    /// How many faces past the dial role's hold a read slot now: each is made at its place's first
    /// face.
    #[cfg(all(test, feature = "std", feature = "listen", wz_on_use))]
    pub(crate) fn faces_made(&self) -> usize {
        self.direct.iter().skip(1).count()
    }

    /// Make the read slot of every row of the face table past the dial role's, as each row's
    /// first face would: for a test that reads every row's slot with no face taken.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        any(wz_on_use, wz_face_spans)
    ))]
    pub(crate) fn make_every_face(&self) {
        let core = self.core.lock();
        for at in 1..self.direct.len() {
            assert!(
                make_face_row(&self.direct, at, || core.0.face_router()).is_some(),
                "the test allocator answers"
            );
        }
    }

    /// Open the session's one link: the first endpoint dialled, and the link stepped on this thread
    /// until it is up, or the life ends the session with why the last endpoint came to no link. A
    /// session with no endpoint to dial is open at once. Never inlined, as the open of a build
    /// whose links are tasks is not. With [`OpenUntil::DialBegun`] the open returns once the
    /// first endpoint is dialled, and the steps that follow complete the handshake as a read
    /// completes a dial begun again after a loss.
    #[inline(never)]
    pub(super) fn open_links(&self, until: OpenUntil) -> Result<(), OpenError> {
        // The open is the session's reader for its handshake's turns, before anything reads it.
        let mut seat = self.seat.sit_when_free(&self.core);
        let mut held = self.direct.dial().hold_slot();
        let slot = &mut held.0;
        {
            let mut core = self.core.lock_called();
            let core = &mut core.0;
            #[cfg(feature = "key-set-closed")]
            core.install_key_gates();
            #[cfg(wz_interest_future)]
            core.keep_peer_interests();
            core.open_ports()?;
            // Each group's row is made before its place takes the group's record, where the
            // tables take their memory on use (`Self::make_row`).
            core.join_groups(|core, at| {
                if self.make_row(core, at) {
                    Ok(())
                } else {
                    Err(heap_refused(core::mem::size_of::<DirectFace<L, C>>()).into())
                }
            })?;
            // Each group's row is the group's from its join on, which its read walks to.
            #[cfg(feature = "group")]
            for group in core.engine.groups.joins() {
                self.direct.hold_group(group.at());
            }
        }
        // Each group's first step sends its first JOIN, with the session let go of as a read
        // steps it; a group whose link did not open fails the open.
        #[cfg(feature = "group")]
        self.first_group_steps()?;
        let face = self.direct.dial();
        // What the open's look owes the face's place, paid once the session is let go of.
        let mut debt = SiteDebt::NONE;
        let partial = {
            let mut core = self.core.lock_called();
            let core = &mut core.0;
            if !crate::arena::dials_of(
                core.engine.transport.endpoints.dials(),
                core.engine.transport.endpoints.listens(),
                core.engine.config.groups.len(),
            ) {
                // A dial role that dials nothing has no link to look at and no time of its own:
                // its face rests from the open on.
                #[cfg(any(feature = "listen", feature = "group"))]
                face.read.marks.set_rests(true);
                // What the open moved (each group's face placed and first stepped) is settled
                // here, as the look that brings a dialled link up settles it: a count the open
                // left moved would bound the first read's wait at nothing (`Self::link_wait`).
                core.engine.settle_ledger(&mut core.session);
                return Ok(());
            }
            // An open that no endpoint answers ends once its retry is over, unless its face rests
            // (`Core::rest_or_require`).
            let partial = core.rest_or_require();
            let now_us = core.now_us();
            self.drive_link(face, core, slot, LinkInput::Open, now_us, &mut debt)
                .map_err(|why| dial_refusal(why, partial))?;
            partial
        };
        debt.pay(&face.site);
        if until == OpenUntil::DialBegun {
            return Ok(());
        }
        // The handshake's turns, the pump's of the dial role's row alone (`Self::pump`), its slot
        // held across them: the open returns at the turn that brought the link up.
        let mut turn = LinkTurn::UNSET;
        let pumped = self.pump(
            &mut seat,
            Pumping::Open {
                slot: held,
                turn: &mut turn,
            },
            NO_STEP_BOUND_MS,
        );
        if let Some(why) = turn.end.take() {
            return Err(dial_refusal(why, partial));
        }
        pumped.map_err(|SessionClosed| OpenError::NoEndpoint)?;
        #[cfg(feature = "listen")]
        self.open_besides(&mut seat)?;
        Ok(())
    }

    /// Dial the endpoints the dial role's face left once it came up (`DialSet::Every`), each as a
    /// face of its own, and read until each answered or was given up, as zenoh-pico's peer open
    /// adds each peer before it returns: a face that is not reached is passed over, and the open
    /// goes on. The open reads them as the session's reader, from the seat it holds (`own`).
    #[cfg(feature = "listen")]
    fn open_besides(&self, own: &mut ReaderOwn) -> Result<(), OpenError> {
        self.dial_besides();
        while self.live().is_some_and(|live| live.0.besides_pending()) {
            self.pump(
                own,
                Pumping::Read {
                    #[cfg(feature = "threads")]
                    task: false,
                },
                NO_STEP_BOUND_MS,
            )
            .map_err(|SessionClosed| OpenError::NoEndpoint)?;
        }
        if self.live().is_some_and(|live| live.0.besides_short()) {
            return Err(OpenError::PartialConnectivity);
        }
        Ok(())
    }

    /// The read of a session whose read steps its faces itself: one wait for the input of any
    /// face or the earliest deadline, for at most `most_ms` milliseconds, then each face turned in
    /// the order of the face table's rows (`Self::pump`), every record handed out as it is read.
    /// The read sits in the reader's seat for its pass (`seat::ReaderSeat`). A read that finds the
    /// seat taken reads nothing and returns at once, the reader in the seat reading the links
    /// meanwhile. A read from a
    /// callback reads nothing either: any delivery marks its thread as delivering.
    pub(super) fn read_direct(&self, most_ms: u32) -> Result<(), SessionClosed> {
        // A callback reads nothing either while a delivery other than a read's runs it (a put to
        // the session's own subscribers): a record read here would be handed to a callback inside
        // another.
        if self.deliveries.delivers_here() {
            return self.read_nothing();
        }
        let Some(mut seat) = self.seat.sit(&self.core) else {
            #[cfg(all(test, feature = "threads"))]
            self.takes.seat_refusals.fetch_add(1, Ordering::Relaxed);
            return self.read_nothing();
        };
        self.pump(
            &mut seat,
            Pumping::Read {
                #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
                task: false,
            },
            most_ms,
        )
    }

    /// The read the read task makes, over and over, sitting in the reader's seat for its whole
    /// run (`ReaderBody`), `own` what the seat holds: [`Self::read_direct`], with no bound of its
    /// own ([`NO_STEP_BOUND_MS`]).
    #[cfg(feature = "threads")]
    pub(super) fn read_on_task(&self, own: &mut ReaderOwn) -> Result<(), SessionClosed> {
        self.pump(
            own,
            Pumping::Read {
                #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
                task: true,
            },
            NO_STEP_BOUND_MS,
        )
    }

    /// What a read that reads nothing answers: whether the session is closed.
    fn read_nothing(&self) -> Result<(), SessionClosed> {
        if self.closed.load(Ordering::Acquire) {
            Err(SessionClosed)
        } else {
            Ok(())
        }
    }

    /// The pump of the session's rows, one body for the open and for every read, its caller in
    /// the reader's seat and `own` what the seat holds: a wait for the input of the rows it turns
    /// or their earliest deadline, for at most `most_ms` milliseconds (`Self::pump_wait`), then a
    /// turn of those rows (`Self::turn_rows`).
    ///
    /// A read (`Pumping::Read`) turns, in the order of the face table's rows, each face's life
    /// and pump and each group's session in its row, then runs the session's periodic jobs once
    /// every row was reached. Each row's read slot is taken under the seat (`Self::seat_slot`):
    /// where the dial role's face is the only face and no group is joined
    /// (`crate::arena::TAKES_FACES` false), from before the wait to the read's end; elsewhere for
    /// each row's turn.
    ///
    /// The open (`Pumping::Open`) turns the dial role's row alone, with the slot the open holds
    /// from its first look on: at once, then after each wait, until a turn brings the link up
    /// (`Ok`) or the session ends (`Err`, why the life ended it in the open's turn). Nothing is
    /// handed out, taken or run before the link is up.
    // Out of line: the open, the read task and a program's read call it, and a read asked for a
    // group's JOIN (`CoopEngine::send_join_on_groups`): one body for every caller, where a copy
    // for each was the whole walk again.
    #[inline(never)]
    fn pump<'s>(
        &'s self,
        own: &mut ReaderOwn,
        pumping: Pumping<'_, 's, L, C>,
        most_ms: u32,
    ) -> Result<(), SessionClosed> {
        #[cfg(all(test, feature = "threads"))]
        let _inside = ReaderInside::enter(&self.takes);
        // Whether the first face the read turns is turned whole for the session's bookkeeping,
        // every face it turns resting (`Self::turn_rows`).
        #[cfg(any(feature = "listen", feature = "group"))]
        let mut look_owed = false;
        // Whether the next pass waits before its turn; not where it turns at once, as the open's
        // first pass does, the open's look just made. The faces' dues bound only a wait gathered
        // under the session's lock, which reads them then (`Self::pump_wait`): a pass on the read
        // task's kept set reads none of them.
        let (mut kept_slot, mut turning, mut waits) = match pumping {
            Pumping::Read {
                #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
                task,
            } => {
                #[cfg(not(any(feature = "listen", feature = "group")))]
                let held = Some(self.seat_slot(self.direct.dial()));
                // A group's row rests for its life.
                #[cfg(any(feature = "listen", feature = "group"))]
                let held = {
                    look_owed = self.direct.read_rows().all(|face| face.read.marks.rests());
                    None::<RankedGuard<'s, Confined<RowRead<L, C>>>>
                };
                (
                    held,
                    Turning::Read {
                        #[cfg(all(
                            feature = "threads",
                            any(feature = "listen", feature = "group")
                        ))]
                        task,
                    },
                    true,
                )
            }
            Pumping::Open { slot, turn } => (Some(slot), Turning::Open(turn), false),
        };
        // What each pass's wait finds ready, written in place by the pass and lent to its turn.
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        let mut ready = ReadyRun::new_static();
        let read = loop {
            let waited = if waits {
                match self.pump_wait(
                    own,
                    &turning,
                    most_ms,
                    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
                    &mut ready,
                ) {
                    ControlFlow::Break(read) => break read,
                    ControlFlow::Continue(waited) => waited,
                }
            } else {
                Waited::none()
            };
            let read = self.turn_rows(
                own,
                waited,
                &mut turning,
                #[cfg(any(feature = "listen", feature = "group"))]
                &mut look_owed,
                &mut kept_slot,
            );
            match &turning {
                Turning::Read { .. } => break read,
                Turning::Open(turn) if read.is_err() || turn.opens() => break read,
                Turning::Open(_) => {}
            }
            // A pass after the first waits, for the faces' dues as the passes before it left them.
            waits = true;
        };
        match turning {
            Turning::Read { .. } => self.read_ends(kept_slot.as_deref_mut(), read),
            Turning::Open(_) => read,
        }
    }

    /// The pump's one wait over the rows (`Self::pump`) `turning` names, in the buffer `own`
    /// holds: for a read, again on the wait its last pass kept, with nothing of the session held,
    /// where that pass was steady (`Self::wait_on_kept`); else gathered under the session's lock
    /// over every face's and port's input and the earliest of the rows' dues, read for it
    /// (`Self::pass_wait_due`), for at most `most_ms` milliseconds (`Self::link_wait`); then, for the faces found quiet, one take of the
    /// session's lock that tells what the wait found and reads the clock and the session's own
    /// dues. `Break` with what the read answers where its rows are not turned (the session closed,
    /// a look owed); `Continue` with what the wait leaves their turn, a value handed straight to
    /// it (`Self::turn_rows`).
    #[inline(always)]
    fn pump_wait<'r>(
        &self,
        own: &mut ReaderOwn,
        turning: &Turning<'_>,
        most_ms: u32,
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        ready: &'r mut ReadyRun,
    ) -> ControlFlow<Result<(), SessionClosed>, Waited<'r>> {
        // The open's wait is followed by its turn of the dial role's row whatever it finds: it
        // lets no group's step wait in its stead and settles no count before the link is up
        // (`Self::link_wait`'s `looks`).
        let reading = matches!(turning, Turning::Read { .. });
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        let task = matches!(turning, Turning::Read { task: true });
        // The wait the read task's last pass kept serves this one where it can, with nothing of
        // the session held; else it names the bound of the wait gathered below. A wait the task
        // kept as its run ended is told and put back before another read gathers its own.
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        if !task {
            if let Some(kept) = own.kept.take() {
                self.end_wait(&mut own.room, Some(kept.wait), false);
            }
        }
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        let most_ms = if task {
            match self.wait_on_kept(own, most_ms, ready) {
                ControlFlow::Break((wait, pass)) => {
                    return ControlFlow::Continue(Waited {
                        wait: Some(wait),
                        told: false,
                        pass: Some(pass.with(ready)),
                        #[cfg(feature = "group")]
                        awaited_us: None,
                    });
                }
                ControlFlow::Continue(most_ms) => most_ms,
            }
        } else {
            most_ms
        };
        // Where the one input the read would wait on is a group's, the group's step waits in
        // its receive instead, for as long (`Self::link_wait`).
        #[cfg(feature = "group")]
        let mut awaited_us = None;
        #[cfg(feature = "group")]
        let awaits = reading.then_some(&mut awaited_us);
        #[cfg(not(feature = "group"))]
        let awaits = None;
        // A wait the pass gathers reads the faces' dues; a wait made again on the kept one did not.
        #[cfg(test)]
        self.takes.pass_gathers.fetch_add(1, Ordering::Relaxed);
        let Some(mut wait) = self.link_wait(
            &mut own.room,
            self.pass_wait_due(),
            most_ms,
            reading,
            awaits,
        ) else {
            return ControlFlow::Break(Err(SessionClosed));
        };
        #[cfg(test)]
        self.takes.wait(&wait);
        #[cfg(feature = "group")]
        let waits = awaited_us.is_none();
        #[cfg(not(feature = "group"))]
        let waits = true;
        // A read's wait is a quiet pass's where every face it turns that does not rest was found
        // quiet by its last look, which a test counts.
        #[cfg(all(
            test,
            all(feature = "threads", any(feature = "listen", feature = "group"))
        ))]
        let quiet = waits && task && self.faces_all_quiet() && self.takes.quiet_wait_of(&wait);
        if waits {
            #[cfg(feature = "group")]
            self.rest_groups_on_their_input();
            wait.wait(self.rooms.waits(), sleep_ms);
        }
        #[cfg(all(
            test,
            all(feature = "threads", any(feature = "listen", feature = "group"))
        ))]
        if quiet {
            self.takes.quiet_waited(&wait);
        }
        // One take of the session's lock for every face found quiet: what the wait found told,
        // the clock read and the session's own dues asked once, as zenoh-pico's read task reads
        // its peers with no look at their leases. Faces turned whole tell it at the first look.
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        let (pass, told) = {
            let (reading, told) = self.quiet_reading(&wait, ready);
            let ready: &ReadyRun = ready;
            (reading.map(|reading| reading.with(ready)), told)
        };
        #[cfg(not(all(feature = "threads", any(feature = "listen", feature = "group"))))]
        let told = false;
        ControlFlow::Continue(Waited {
            wait: Some(wait),
            told,
            #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
            pass,
            #[cfg(not(all(feature = "threads", any(feature = "listen", feature = "group"))))]
            run: PhantomData,
            #[cfg(feature = "group")]
            awaited_us,
        })
    }

    /// A turn of the rows after a wait (`Self::pump_wait`), `waited` what the wait left, of the
    /// rows `turning` names: each face's row turned in the order of the face table
    /// (`Self::row_turn`), a group's row where it lies by the same turn, then, for a read, the
    /// records handed out, the connections taken and the jobs run. What the wait found is told by
    /// the first look where no take told it before; the wait is kept in `own` for the next pass
    /// where this one was steady (every face it turned stepped with no look, nothing else owed),
    /// and its buffer put back otherwise. The read as the turn left it. `look_owed`: the first
    /// face is turned whole for the session's bookkeeping where every face rests; `kept_slot`:
    /// the dial role's slot that a read of that face alone, and the open, hold across the wait.
    #[inline(always)]
    fn turn_rows(
        &self,
        own: &mut ReaderOwn,
        waited: Waited<'_>,
        turning: &mut Turning<'_>,
        #[cfg(any(feature = "listen", feature = "group"))] look_owed: &mut bool,
        kept_slot: &mut Option<RankedGuard<'_, Confined<RowRead<L, C>>>>,
    ) -> Result<(), SessionClosed> {
        let Waited {
            wait,
            told,
            #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
            pass,
            #[cfg(not(all(feature = "threads", any(feature = "listen", feature = "group"))))]
                run: _,
            #[cfg(feature = "group")]
            awaited_us,
        } = waited;
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        let mut steps = PassSteps::new();
        let mut read = Ok(());
        let mut jobs_due_ms = None;
        #[cfg(feature = "listen")]
        let mut accepts = false;
        #[cfg(feature = "listen")]
        let mut besides = false;
        // Where each face's look writes what it came to, read before the next face is turned: the
        // open's own turn where the open turns its dial row.
        let mut own_turn = LinkTurn::UNSET;
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        let task = matches!(turning, Turning::Read { task: true });
        let (opening, turn) = match turning {
            Turning::Read { .. } => (false, &mut own_turn),
            Turning::Open(turn) => (true, &mut **turn),
        };
        // The open's pass owes its dial row a look whether the row rests or not.
        #[cfg(any(feature = "listen", feature = "group"))]
        if opening {
            *look_owed = true;
        }
        let dial = self.direct.dial();
        let mut walk = RowWalk::new(
            if told { None } else { wait.as_ref() },
            #[cfg(feature = "group")]
            awaited_us,
        );
        for face in self
            .direct
            .walked()
            .filter(|face| !opening || core::ptr::eq(*face, dial))
        {
            match self.face_pass(
                face,
                #[cfg(any(feature = "listen", feature = "group"))]
                look_owed,
                kept_slot,
                &mut walk,
                #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
                pass.as_ref(),
                turn,
            ) {
                #[cfg(any(feature = "listen", feature = "group"))]
                FacePass::Passed => continue,
                #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
                FacePass::Turned(Some(FaceStep::Quiet(entry))) => {
                    steps.own(entry);
                    continue;
                }
                FacePass::Turned(Some(FaceStep::Looked)) => {}
                FacePass::Turned(None) => {
                    read = Err(SessionClosed);
                    break;
                }
            }
            #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
            steps.whole();
            if turn.end.is_some() {
                read = Err(SessionClosed);
                break;
            }
            jobs_due_ms = turn.jobs_due_ms;
            #[cfg(feature = "listen")]
            {
                accepts |= turn.accepts;
                besides |= turn.besides;
            }
        }
        let told = walk.untold.is_none();
        // The open hands nothing out, takes no connection and runs no job before its link is up.
        if opening {
            self.end_wait(&mut own.room, wait, told);
            return read;
        }
        // What the faces' and the groups' records left to hand out, handed out once for the
        // read rather than once a face and once a run of Pushes, with no slot held but the one
        // kept across the wait; a callback's read reads nothing inside the delivery
        // (`Self::read_direct`).
        self.deliver();
        // Kept for the next pass, which waits on it again with nothing held, where this one
        // stepped every face it turned with no look and owed nothing else: what a whole turn
        // serves is served by the next read. A program's read returns once its pass is done, as
        // zenoh-pico's `zp_read` does.
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        let wait = match (wait, pass.as_ref()) {
            (Some(made @ IdleWait::Input { .. }), Some(pass))
                if task
                    && read.is_ok()
                    && steps.steady()
                    && jobs_due_ms.is_none()
                    && !self.closed.load(Ordering::Acquire) =>
            {
                own.kept = Some(KeptWait {
                    wait: made,
                    owns: steps.owns,
                    now_us: pass.now_us,
                });
                None
            }
            (wait, _) => wait,
        };
        self.end_wait(&mut own.room, wait, told);
        // Taken with no face's slot held: each connection's face is made in its row's place,
        // which is taken before the session's lock as every read of a face takes them.
        #[cfg(feature = "listen")]
        if accepts && read.is_ok() {
            read = self.accept_links();
        }
        // The endpoints the dial role's settled face leaves are dialled with no face's slot held,
        // each face's row made as a taken link's is.
        #[cfg(feature = "listen")]
        if besides && read.is_ok() {
            self.dial_besides();
        }
        if read.is_ok() {
            if let Some(started_ms) = jobs_due_ms {
                self.run_due_tickers(started_ms);
            }
        }
        read
    }

    /// The end of a pass's wait `wait`, `told` whether a take of the session's lock told what it
    /// found: told now, under a take of its own, where none did, and its buffer put back in `room`.
    // Out of line: the open's turn, a read's turn and a read on the read task's kept wait each end
    // their wait here, where a copy at each was measured larger.
    #[inline(never)]
    fn end_wait(&self, room: &mut WaitRoom, wait: Option<IdleWait>, told: bool) {
        let Some(wait) = wait else {
            return;
        };
        if !told && matches!(wait, IdleWait::Input { .. }) {
            if let Some(mut held) = self.live() {
                self.tell_found(&mut held.0, &wait);
            }
        }
        room.put_back(wait);
    }

    /// Tell the links and ports what `wait` found, under the session's lock `core`
    /// (`LinkSupervisor::seen`): a port it found ready is asked at the next look, and each link
    /// its owner waits on reads its stack by what was found there.
    #[inline(always)]
    fn tell_found(&self, core: &mut Core<L, C>, wait: &IdleWait) {
        core.engine.transport.links.seen(&core.session.faces, wait);
    }

    /// One row in a pass of the pump (`Self::turn_rows`): passed over where it holds nothing, or
    /// where it holds a face that rests and the pass owes no look (`look_owed`); else turned
    /// (`Self::row_turn`) with the slot the pass kept across its wait or one taken under the
    /// seat. A group's row never rests and is turned with its own slot, `walk` carrying the
    /// reading of the face turned before it. Out of line, so the pass's walk holds one copy of
    /// the turn whatever its mode.
    #[inline(never)]
    fn face_pass(
        &self,
        face: &DirectFace<L, C>,
        #[cfg(any(feature = "listen", feature = "group"))] look_owed: &mut bool,
        kept_slot: &mut Option<RankedGuard<'_, Confined<RowRead<L, C>>>>,
        walk: &mut RowWalk<'_>,
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))] pass: Option<
            &QuietPass<'_>,
        >,
        turn: &mut LinkTurn,
    ) -> FacePass {
        #[cfg(any(feature = "listen", feature = "group"))]
        let kind = face.read.marks.kind();
        // A face at rest (`ReadHalf::marks`) is passed over while another face is turned,
        // whose look serves the session's own bookkeeping (the ledger, the gets, the jobs,
        // the ports). Where every face the read turns rests, the first is turned all the
        // same, in its place, for that bookkeeping, so a group's row past it is turned at
        // its reading.
        #[cfg(any(feature = "listen", feature = "group"))]
        let passed = match kind {
            RowKind::Free => true,
            RowKind::Group => cfg!(not(feature = "group")),
            RowKind::Face => face.read.marks.rests() && !core::mem::take(look_owed),
        };
        #[cfg(any(feature = "listen", feature = "group"))]
        if passed {
            return FacePass::Passed;
        }
        // The slot kept across the wait is the dial role's, the one face such a read turns.
        #[cfg(feature = "group")]
        let kept_here = kind == RowKind::Face;
        #[cfg(not(feature = "group"))]
        let kept_here = true;
        let mut taken = None;
        let slot = match kept_slot.as_deref_mut() {
            Some(held) if kept_here => &mut held.0,
            _ => &mut taken.insert(self.seat_slot(face)).0,
        };
        // A face found quiet is stepped with no look while its look owes it nothing.
        FacePass::Turned(self.row_turn(
            face,
            slot,
            walk,
            #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
            pass,
            turn,
        ))
    }

    /// `face`'s read slot, taken for a read's turn by the reader in the session's seat, counted by
    /// a test. Every taker of a read slot sits in the seat (the read, the open, the close), so no
    /// other holds it: a debug build fails a take
    /// that finds it held, which a release build waits out.
    #[inline(always)]
    fn seat_slot<'f>(
        &self,
        face: &'f DirectFace<L, C>,
    ) -> RankedGuard<'f, Confined<RowRead<L, C>>> {
        #[cfg(test)]
        self.takes.read_slot_takes.fetch_add(1, Ordering::Relaxed);
        let slot = face.try_slot();
        debug_assert!(slot.is_some(), "a read slot is the seated reader's alone");
        slot.unwrap_or_else(|| face.hold_slot())
    }

    /// What a read comes to, `read` as its turns left it. A close made while the read stepped a
    /// pump (a callback's) ended the link's life but left the pump, which the read held: each goes
    /// now, once no step of it is under way, with its face's place emptied, or, where a send holds
    /// the place, left holding its parts for the face's drop, as no read pays the closed session's
    /// places (`SiteDebt::forgo`): through `kept`, the slot the read holds across its wait where it
    /// holds one, and elsewhere through each face's slot, taken again under the seat.
    #[inline(always)]
    fn read_ends(
        &self,
        kept: Option<&mut Confined<RowRead<L, C>>>,
        read: Result<(), SessionClosed>,
    ) -> Result<(), SessionClosed> {
        if !self.closed.load(Ordering::Acquire) {
            return read;
        }
        match kept {
            // The slot a read holds across its wait is the dial role's, the one face's.
            Some(held) => self.direct.dial().let_go(&mut held.0).forgo(),
            None => {
                for face in self.turned() {
                    let mut held = face.hold_slot();
                    face.let_go(&mut held.0).forgo();
                }
            }
        }
        Err(SessionClosed)
    }

    /// Whether every face a read turns that does not rest was found quiet by its last look, and
    /// one at least: the read's wait is then a quiet pass's, which a test counts.
    #[cfg(all(
        test,
        all(feature = "threads", any(feature = "listen", feature = "group"))
    ))]
    fn faces_all_quiet(&self) -> bool {
        let mut any = false;
        let all = self.direct.walked().all(|face| {
            let marks = &face.read.marks;
            if marks.kind() != RowKind::Face || marks.rests() {
                return true;
            }
            any = true;
            marks.quiet_until_us().is_some()
        });
        all && any
    }

    /// The take of the session's lock that serves every face a read found quiet, made once the
    /// read's wait `wait` is over: what the wait found told, with what it found ready kept for the
    /// faces' steps, the clock read, and the session asked whether it owes a look of its own
    /// (`Self::quiet_dues`). The reading, `None` where no face is quiet, the session closed or it
    /// owes a look (the faces then each turned whole), and whether the take told the wait.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn quiet_reading(&self, wait: &IdleWait, ready: &mut ReadyRun) -> (Option<PassReading>, bool) {
        if !self
            .direct
            .walked()
            .any(|face| face.read.marks.quiet_until_us().is_some())
        {
            return (None, false);
        }
        ready.clear();
        // A wait that waited on no entry found every face as ready as its step makes it.
        let every = match wait {
            IdleWait::Input { .. } => wait
                .found()
                .iter()
                .any(|entry| ready.push(entry.on).is_err()),
            _ => true,
        };
        let Some(mut held) = self.live() else {
            return (None, false);
        };
        // Marked as a read working out its wait, which holds no send: a droppable publish that
        // finds the session held tries it again at once (`LinkRooms::for_held`).
        let _waiting = SendingOn::enter(&self.sending_on, Holder::Waiting);
        let core = &mut held.0;
        self.tell_found(core, wait);
        let pass = self.quiet_dues(core).map(|(now_us, now_ms)| PassReading {
            now_us,
            now_ms,
            every,
        });
        (pass, true)
    }

    /// The wait the last pass kept in `own`, made again with nothing of the session held where
    /// that pass was steady and every face it turns is still found quiet with nothing owed by its
    /// facts: bounded by the faces' quiet deadlines and dues from the last pass's reading and by
    /// `most_ms`, the clock and the session's own due read with nothing held
    /// (`Self::quiet_now_us`). Anything a fact says changed ends the run on the kept wait: the pass
    /// gathers its wait whole, the kept buffer put back. A wait that found an entry no face of the
    /// pass stepped ready (a port, the session's wake) ends it too, the gathered wait then a look,
    /// since the wake this wait took is not there for it to find; so does a look the session owes
    /// of its own, what the kept wait found told and its buffer put back, the pass then a whole
    /// turn with no wait. `Break` with the wait and the pass's reading where the kept wait served
    /// it; `Continue` with the bound of the wait to gather where it did not: `most_ms`, or none for
    /// a look.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn wait_on_kept(
        &self,
        own: &mut ReaderOwn,
        most_ms: u32,
        ready: &mut ReadyRun,
    ) -> ControlFlow<(IdleWait, PassReading), u32> {
        let Some(mut kept) = own.kept.take() else {
            return ControlFlow::Continue(most_ms);
        };
        match self.kept_pass(&mut kept, most_ms, ready) {
            KeptPass::Served(pass) => ControlFlow::Break((kept.wait, pass)),
            KeptPass::Gather(most_ms) => {
                own.room.put_back(kept.wait);
                ControlFlow::Continue(most_ms)
            }
            KeptPass::Owed => {
                self.end_wait(&mut own.room, Some(kept.wait), false);
                ControlFlow::Continue(0)
            }
        }
    }

    /// The pass on the wait `kept` the last pass kept ([`Self::wait_on_kept`]): its wait made
    /// again in place, or why it is not.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn kept_pass(&self, kept: &mut KeptWait, most_ms: u32, ready: &mut ReadyRun) -> KeptPass {
        // Until a wait on the buffer is made this pass, it found nothing: the last pass served what
        // the last wait found, and a wait put back unwaited tells no port it was ready
        // (`LinkSupervisor::seen`). Told every entry found, it would mark a port ready with no
        // connection waiting, whose asking moves the links' count and owes the session a look.
        match &mut kept.wait {
            IdleWait::Input { found, .. } => *found = 0,
            _ => return KeptPass::Gather(most_ms),
        }
        let mut holds_input = false;
        let mut until_us = u64::MAX;
        // The faces the pass would step, counted against those the last one stepped: a face gone
        // or come since leaves the kept wait naming a link no face of the pass reads.
        let mut faces = 0usize;
        for face in self.direct.walked() {
            let marks = &face.read.marks;
            match marks.kind() {
                RowKind::Group => return KeptPass::Gather(most_ms),
                RowKind::Free => continue,
                RowKind::Face if marks.rests() => continue,
                RowKind::Face => {}
            }
            let Some(quiet_until_us) = marks.quiet_until_us() else {
                return KeptPass::Gather(most_ms);
            };
            let facts = face.site.facts();
            if facts.owes_write() || face.end.over() {
                return KeptPass::Gather(most_ms);
            }
            let read = facts.read();
            if read.waits_for_buffer || !read.established {
                return KeptPass::Gather(most_ms);
            }
            faces = faces.saturating_add(1);
            holds_input |= read.holds_input;
            until_us = until_us
                .min(quiet_until_us)
                .min(face.wait_due_us(self.epoch_us));
        }
        if faces != kept.owns.len() {
            return KeptPass::Gather(most_ms);
        }
        // The session's own due as its last hold left it bounds the wait as the faces' dues do,
        // and one owed now, a count a step moved among them, is served by a pass gathered whole
        // before any wait; a cell word, the confined form's, is read under the lock alone, after it
        // (`Self::quiet_dues`).
        if <LinkWord as RowWordRead>::UNLOCKED {
            match self.core.due.due_us(self.epoch_us) {
                Some(due_us) if due_us > kept.now_us => until_us = until_us.min(due_us),
                _ => return KeptPass::Owed,
            }
        }
        ready.clear();
        let every = holds_input;
        if !holds_input {
            // A deadline or a due that came by the last pass's reading is served by a pass gathered
            // whole, never by a wait on the kept buffer bounded at nothing.
            let Some(left_ms) = kept_wait_ms(until_us, kept.now_us, most_ms) else {
                return KeptPass::Gather(most_ms);
            };
            #[cfg(test)]
            self.takes.polls.fetch_add(1, Ordering::Relaxed);
            #[cfg(test)]
            self.takes.kept_waits.fetch_add(1, Ordering::Relaxed);
            #[cfg(test)]
            self.takes.quiet_wait_bound(left_ms);
            let set = &mut kept.wait;
            if let IdleWait::Input { ms, .. } = set {
                *ms = left_ms;
            }
            set.wait(self.rooms.waits(), sleep_ms);
            let found = set.found();
            #[cfg(test)]
            self.takes.quiet_wait_ended(!found.is_empty());
            // An entry no face of the pass owns (a port, the session's wake) is served by a pass
            // gathered whole, whose wait is then a look: the wait just made took the wake.
            if found.iter().any(|entry| !kept.owns.contains(&entry.on)) {
                return KeptPass::Gather(0);
            }
            for entry in found {
                if ready.push(entry.on).is_err() {
                    return KeptPass::Gather(0);
                }
            }
        }
        // The session's own dues are the word its last hold left (`Self::quiet_now_us`), so the
        // pass takes no lock for them; a cell word, the confined form's, is read under the lock
        // alone (`Self::quiet_dues`).
        let now_us = if <LinkWord as RowWordRead>::UNLOCKED {
            self.quiet_now_us()
        } else {
            let Some(held) = self.live() else {
                return KeptPass::Owed;
            };
            let _waiting = SendingOn::enter(&self.sending_on, Holder::Waiting);
            self.quiet_dues(&held.0).map(|(now_us, _)| now_us)
        };
        let Some(now_us) = now_us else {
            return KeptPass::Owed;
        };
        // On the epoch the links' sessions measure on, as `CoopTime::ms_at` reads it.
        KeptPass::Served(PassReading {
            now_us,
            now_ms: now_us.saturating_sub(self.epoch_us) / 1000,
            every,
        })
    }

    /// The session's clock, read with nothing of the session held, where the session owes no look
    /// of its own at that reading, as its last hold left its due (`SessionDue`): what a pass on the
    /// kept set steps its faces at with no take of the lock. `None` where it owes one, the read
    /// then ending for the next to serve it, and once it is closed. A hold another thread makes meanwhile is read
    /// by the next pass, as one made after a take of the lock would be.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    #[inline]
    fn quiet_now_us(&self) -> Option<u64> {
        let due = &self.core.due;
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        let due_us = due.due_us(self.epoch_us)?;
        let now_us = due.clock.now_us();
        (now_us < due_us).then_some(now_us)
    }

    /// The session's due as its last hold left it (`SessionDue`), in the links' milliseconds:
    /// what a test of the word reads (`tests::listen_host`, `std`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn quiet_due_word(&self) -> u64 {
        self.core.due.due_ms()
    }

    /// Owe the session's bookkeeping at its next look (`Ledger::owe`), under one hold: what a test
    /// of the word moves (`tests::listen_host`, `std`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn owe_bookkeeping(&self) {
        self.core.lock().0.engine.ledger.owe();
    }

    /// The clock read and the session asked whether it owes a look of its own by its due as a hold
    /// leaves it (`Core::quiet_due_ms`), under the session's lock `core`: the reading, in
    /// microseconds and on the links' sessions' epoch, where it owes none; `None` where it owes one.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn quiet_dues(&self, core: &Core<L, C>) -> Option<(u64, u64)> {
        let now_us = core.now_us();
        let now_ms = core.engine.session_time.ms_at(now_us);
        // The session's own due as the word every hold leaves reads it (`Core::quiet_due_ms`): one
        // reading of what the session owes for this pass and for a pass on the kept set.
        let due_ms = core.quiet_due_ms();
        let owed = due_ms == wz_session_core::due_word::DUE_READ_ANEW || now_ms >= due_ms;
        // A link's due word that came is read by whole turns; a cell word, the confined form's,
        // is read here, under the session's lock alone (an atomic one by each face's step).
        let owed = owed
            || (!<LinkWord as RowWordRead>::UNLOCKED
                && self
                    .direct
                    .walked()
                    .any(|face| face.word_due_us(self.epoch_us) <= now_us));
        if owed {
            return None;
        }
        Some((now_us, now_ms))
    }

    /// Whether `face`'s look is due at `pass`'s reading, read off its row and its facts with
    /// nothing of the session held (`Self::row_turn`): its quiet deadline came or no look found it
    /// quiet, its facts say its link owes a write, waits for a buffer, is over or not
    /// established, a chain is staged in its Router, or its pump's due or its due word came. A
    /// due word that came (re-armed from elsewhere, or a deadline to judge) is read by a whole
    /// turn, whose step reads the link's deadlines and holds the word again.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn look_due(
        &self,
        face: &DirectFace<L, C>,
        slot: &RowRead<L, C>,
        pass: &QuietPass<'_>,
    ) -> bool {
        if face
            .read
            .marks
            .quiet_until_us()
            .is_none_or(|until_us| pass.now_us >= until_us)
        {
            return true;
        }
        let facts = face.site.facts();
        let read = facts.read();
        facts.owes_write()
            || face.end.over()
            || read.waits_for_buffer
            || !read.established
            || slot.rx().router().due_ms() != u64::MAX
            || pass.now_us >= face.read.due.pump_us()
            || pass.now_us >= face.wait_due_us(self.epoch_us)
    }

    /// The look of a group's row `face` in its turn (`Self::row_turn`), `slot` the row's read slot,
    /// taken by a try before the session's lock as every read slot is, at `walk`'s reading of the
    /// clock or one of its own where the walk took none. `after`: `None` for the turn's first look,
    /// else whether the step it follows ended the group's session.
    ///
    /// The first look moves the group on under the session's lock (`Core::upkeep_group`: the end
    /// of its last session read, a join again whose time came made), then pays what the group's
    /// last join owed the row: the join's session built in the row (`LinkRx::seat_group`). A look
    /// after a step that ended the session closes its link under the row's send place, lets the
    /// session go, its place kept in the row for the group's next join, and reads its end; a look
    /// after a step that ran on reads nothing of the upkeep. Every look writes the row's due, and a
    /// look after a step asks for the members' keyexprs once the join's first JOIN has left, so no
    /// ask leaves ahead of the JOIN. A look that finds the session closed leaves the group, as the
    /// close leaves each row no read holds (`CoopEngine::leave_group_rows`): `None`, which ends
    /// the read as a face's look that finds it closed ends it.
    // Out of line: a row's turn looks at a group twice, and the open turns each group's row too.
    #[cfg(feature = "group")]
    #[inline(never)]
    fn group_look(
        &self,
        face: &DirectFace<L, C>,
        slot: &mut RowRead<L, C>,
        walk: &mut RowWalk<'_>,
        after: Option<bool>,
    ) -> Option<()> {
        let place = face.at();
        let ended = after == Some(true);
        // What changes the group's send half (the end's reading and a join again, which places the
        // next join's transport in the row, and the seat of a join, whose session opens it) is
        // changed with the row's send place held, taken before the session's lock as every send on
        // the row takes them: a look that owes such a change lets the session go and takes the
        // place first. An empty place is one no join was seated in, whose parts no sender reaches.
        let mut row: Option<GroupRowHold<'_, L, C>> = None;
        // A session that ended lets its link go: the send half of its transport is the row's send
        // place's, closed under that place.
        if ended {
            #[cfg(test)]
            self.takes.group_end_waits.fetch_add(1, Ordering::Relaxed);
            row = face.group_place();
            if let Some(tx) = row.as_mut().and_then(|hold| hold.tx()) {
                tx.close_link();
            }
        }
        let mut took_row = ended;
        let mut lets_go = ended;
        let (joined, asks) = loop {
            let mut held = self.core.lock();
            // The ended session's transport goes before the group is joined again
            // (`Core::upkeep_group`), a join that takes what the transport held of the stack's.
            // What the row shares with the group's face is let go of under the session's lock,
            // closed or not: a close let go of the face's handles under it.
            if core::mem::take(&mut lets_go) {
                if let Some(pump) = slot.rx_mut().group.as_mut() {
                    pump.let_go();
                }
            }
            if self.closed.load(Ordering::Acquire) {
                drop(held);
                drop(row);
                self.leave_group_row(face, slot);
                return None;
            }
            let state = &mut held.0;
            let read_us = walk.read_us.unwrap_or_else(|| state.engine.clock.now_us());
            if !took_row
                && group_at(&state.session.faces, &state.engine.groups, place)
                    .is_some_and(|group| group.changes_send_half(read_us))
            {
                took_row = true;
                drop(held);
                row = face.group_place();
                continue;
            }
            if after != Some(false) {
                let redial_ms = state.engine.config.redial_ms;
                state.upkeep_group(place, read_us, redial_ms);
                // A first join the stack refused after the open returned is judged before its
                // seat is taken, and a join of a group none of whose joins was joined whose link
                // did not open is judged as one the stack refused: a refusal that ends the session
                // ends it here, the group's row left as a closed session leaves it.
                let judged = if ended {
                    state.group_link_judged(place, read_us)
                } else {
                    state.group_join_judged(place, read_us)
                };
                if !judged {
                    drop(held);
                    drop(row);
                    self.end_with_links();
                    self.leave_group_row(face, slot);
                    return None;
                }
            }
            // A group keeps its place across its joins.
            let seated = group_at_mut(&state.session.faces, &mut state.engine.groups, place)
                .and_then(|group| {
                    let seat = group.take_seat()?;
                    // The join's replies are tried through the row's send place from its first step.
                    group.seat_row(face);
                    Some(seat)
                });
            let mut joined = None;
            if let Some(super::group::JoinSeat { seat, tx }) = seated {
                #[cfg(all(
                    test,
                    feature = "std",
                    feature = "app-transport",
                    not(feature = "threads")
                ))]
                if slot.rx().group.is_none() {
                    state.engine.group_places_made += 1;
                }
                slot.rx_mut().seat_group(
                    face,
                    state.engine.local.runtime(),
                    &state.engine.session_time,
                    seat,
                );
                joined = Some(tx);
            }
            // A join is joined once its session went past its first step, which a look after a step
            // that did not end it reads.
            let went_on = after == Some(false)
                && group_at_mut(&state.session.faces, &mut state.engine.groups, place)
                    .is_some_and(GroupFace::went_on);
            // Whether a group is joined changes only with what this look changes under the row's
            // send place, or with a join that went on: kept where the session's transport is read
            // with no take of its lock (`CoopEngine::has_transport`).
            if took_row || went_on {
                let joined = state.engine.groups.joins().any(|group| group.joined());
                self.groups_joined.store(joined, Ordering::Release);
            }
            // The deploy's domain of the bound starts at one.
            walk.most =
                core::num::NonZeroUsize::new(state.engine.config.limits.group_reads_per_move())
                    .unwrap_or(core::num::NonZeroUsize::MIN);
            let group = group_at(&state.session.faces, &state.engine.groups, place);
            // The group's due is the row's, which a read's wait reads as every face's: the next
            // step of its session, or, once the look read its end, when the group is joined again.
            face.read
                .due
                .set_pump_us(group.and_then(GroupFace::due_us).unwrap_or(u64::MAX));
            let asks = after.is_some() && group.is_some_and(|group| group.owes_asks());
            break (joined, asks);
        };
        // The join's send part goes into the row's send place with the session let go of and the
        // read slot held, in the order a link's parts are placed: a send that holds the place
        // waits for the session, never for this slot. A place the look holds takes it in the place
        // of the join before's; an empty one is given parts.
        if let Some(tx) = joined {
            match row.as_mut() {
                Some(hold) => hold.place_tx(tx),
                None => {
                    let carried = OnThisThread(tx);
                    drop(
                        face.site
                            .hold(FaceHeld::gather(move || DirectParts::group(carried.get()))),
                    );
                }
            }
        }
        drop(row);
        // What the group owes its members is asked with the row's send place waited for and the
        // session taken after it, in the order a send on the row takes them.
        if asks {
            super::group::GroupRowPlace::hold_tx(face, &mut |tx| {
                if let Some(mut held) = self.live() {
                    held.0.ask_group(place, tx);
                }
            });
        }
        Some(())
    }

    /// The step of a group's row `face` in its turn (`Self::row_turn`), `slot` the row's read
    /// slot: `None` where the row holds no running session, else whether the session ended at it.
    ///
    /// Each record a step reads is dispatched under the session's lock, which is let go of before
    /// it is handed out (`DirectSink`), as a face's are, with the row's slot held, so a callback's
    /// read finds it held and reads nothing. A step reads the datagrams of the group's socket up to
    /// `GROUP_READS_PER_MOVE` of them (`walk.most`, as the look before it read the bound), each
    /// datagram's records handed out before the next is received, so a burst is read by one step
    /// of one read, its fixed part (the stop, the carrier, the beacon, the writes) taken once. The
    /// step is made at `walk`'s reading of the session's clock, or at a reading of its own where
    /// the walk took none. What a burst holds past a callback that closed the session is read and
    /// taken by nothing, a closed session's state being reached by no record. The first group whose
    /// receive waits takes `walk.awaited_us`, the time the read made no wait for: it is read in its
    /// receive, with nothing of the session held while it waits, a datagram a step, until that time
    /// is out or the read owes the session a turn ([`super::group::read_awaited`]).
    #[cfg(feature = "group")]
    #[inline(never)]
    fn group_step(
        &self,
        face: &DirectFace<L, C>,
        slot: &mut RowRead<L, C>,
        walk: &mut RowWalk<'_>,
    ) -> Option<bool> {
        // The group's members are peers of its face: their chains lie in the face's Router.
        let LinkRx { group, router, .. } = slot.rx_mut();
        let pump = group.as_mut().filter(|pump| pump.holds_session())?;
        #[cfg(test)]
        if walk.read_us.is_none() {
            self.takes
                .group_steps_own_clock
                .fetch_add(1, Ordering::Relaxed);
        }
        // A burst read to its bound leaves the group's mark of input for the next read's
        // wait, so that read does not wait for what the socket already holds.
        let ended = match walk.awaited_us {
            Some(timeout_us) if pump.awaits_input() => {
                walk.awaited_us = None;
                // A receive that waits may take the group's input out of a wait over the
                // session's links, which a read that makes such a wait puts back first.
                self.groups_rest_owed.store(true, Ordering::Release);
                let since_us = walk.read_us.unwrap_or_else(|| pump.now_us());
                super::group::read_awaited(
                    &mut AwaitedGroup {
                        engine: self,
                        face,
                        pump: &mut *pump,
                        router: &mut *router,
                    },
                    walk.most,
                    since_us.saturating_add(timeout_us),
                    since_us,
                )
            }
            _ => {
                let now_us = walk.read_us.unwrap_or_else(|| pump.now_us());
                self.step_group(face, pump, router, walk.most, now_us)
            }
        };
        // What the session queued after the end of the step's last frame is sent before the slot
        // is let go of, with the row's send place waited for and the session taken after it.
        self.drain_group_replies(&pump.notes());
        Some(ended)
    }

    /// Send what the group's session queued while another holder had its row's send place, once
    /// `notes` say it owes something: the row's place waited for, then the session taken, in the
    /// order a send on the row takes them, with the read's slot held and nothing else. A reply
    /// queued while another thread held the place leaves once that thread lets go of it.
    #[cfg(feature = "group")]
    fn drain_group_replies(&self, notes: &super::group::GroupNotes<'_, SinkOf<L>, C, GroupOf<L>>) {
        if !notes.owes_replies() {
            return;
        }
        notes.hold_row(&mut |tx| {
            if let Some(_held) = self.live() {
                notes.drain_into(tx);
            }
        });
    }

    /// Leave the group whose session `face`'s row holds, `slot` its read slot, which the caller
    /// holds: the row's send place held, then the session, in the order a send on the row takes
    /// them, so the stop's own sends (a batch window's open frames, then the Close) leave through
    /// that place, behind whatever another holder sends there. Out of line: a turn that finds the
    /// session closed before its step and one that finds it closed after, and the close's walk of
    /// the rows, leave through this one body.
    #[cfg(feature = "group")]
    #[inline(never)]
    fn leave_group_row(&self, face: &DirectFace<L, C>, slot: &mut RowRead<L, C>) {
        #[cfg(test)]
        self.takes.group_leave_waits.fetch_add(1, Ordering::Relaxed);
        let held = face.group_place();
        let _core = self.core.lock();
        slot.rx_mut().leave_group(held);
    }

    /// Leave each group whose session a row holds at the session's close, before the close takes
    /// the session's lock: each row's slot taken in the reader's seat, and the row left as its
    /// read would leave it (`Self::leave_group_row`). Where a reader sits in the seat, that read
    /// leaves the rows, finding the session closed after its step (`CoopEngine::group_look`). A session a step closed and let go of
    /// already (`Core::released`) has no group to leave.
    #[cfg(feature = "group")]
    pub(super) fn leave_group_rows(&self) {
        let Some(_seat) = self.seat.sit(&self.core) else {
            return;
        };
        for (_, face) in self.direct.group_rows() {
            let mut slot = face.hold_slot();
            if self.core.lock().0.engine.released {
                return;
            }
            self.leave_group_row(face, &mut slot.0);
        }
    }

    /// The group row `row`'s send part `group`, written through the row's send place, left the
    /// group due where its driver holds a frame its socket refused: the row is marked due at once
    /// and the session's reader woken (`Self::mark_group_due`).
    #[cfg(feature = "group")]
    pub(super) fn group_sent(&self, row: &DirectFace<L, C>, group: &GroupTxOf<L, C>) {
        if group.holds_frame() {
            self.mark_group_due(row);
        }
    }

    /// Mark the group row `row` due at once and wake the session's reader: the cause of a group's
    /// due writes it, and the reader's turn of the row, which reads the clock and holds the tick,
    /// writes when the group is next due (`Self::group_look`). Where no other thread reads the
    /// session, the read that follows finds the row due.
    #[cfg(feature = "group")]
    pub(super) fn mark_group_due(&self, row: &DirectFace<L, C>) {
        row.read.due.lower_pump_us(0);
        #[cfg(feature = "threads")]
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
    }

    /// `step` on the batch window of each group the session joined, where the read steps each
    /// group itself: through each group's row's send place, the one reach of the group's transmit
    /// state, with the session's lock not taken, for a group whose link is open (a join seated, its
    /// session not ended). How many groups' windows took it.
    #[cfg(feature = "group")]
    pub(super) fn batch_group_rows(&self, step: wz_capi_port::BatchStep) -> usize {
        if !self.joins_groups {
            return 0;
        }
        let mut stepped = 0usize;
        for (_, row) in self.direct.group_rows() {
            if self.closed.load(Ordering::Acquire) {
                break;
            }
            // A row whose place holds no send part is a group no join was seated in yet.
            let Some(mut place) = row.group_place() else {
                continue;
            };
            #[cfg(test)]
            self.takes.group_places_held.fetch_add(1, Ordering::Relaxed);
            let Some(tx) = place.tx().filter(|tx| tx.is_live()) else {
                continue;
            };
            match step {
                wz_capi_port::BatchStep::Start => tx.batch_start(),
                wz_capi_port::BatchStep::Flush => tx.batch_flush(),
                wz_capi_port::BatchStep::Stop => tx.batch_stop(),
            }
            self.group_sent(row, tx);
            stepped = stepped.saturating_add(1);
        }
        stepped
    }

    /// One step of a group's session, `pump` in `face`'s row, whose slot the read holds, reading
    /// up to `most` datagrams at `now_us`, its members' chains staged in `router`, the Router of
    /// the group's face: what it reads handed out as it is read, and the drains its Pushes put
    /// off made after it. Whether the session ended at it.
    ///
    /// The step's own sends (its beacon, the group's keep-alive, what the socket refused) leave
    /// through the group's row's send place: at the session's due the place is held, waited for
    /// before the session's lock as every send on the row takes them, and let go of once those
    /// sends are made, before any record is handed out (`GroupHost::sent`). A step before the due
    /// waits for nothing: its sends try the place, and one another holder has leaves its frames
    /// to that holder's sends and its beacon to a step at the due.
    #[cfg(feature = "group")]
    fn step_group(
        &self,
        face: &DirectFace<L, C>,
        pump: &mut super::group::GroupPump<SinkOf<L>, C, GroupOf<L>>,
        router: &mut SessionReassembly,
        most: core::num::NonZeroUsize,
        now_us: u64,
    ) -> bool {
        // A group's session is of one thread's types, which it shares with the group's face in
        // the session's state (the stage, the link, the members' rows, the end): with other
        // threads (`threads`) it is stepped with the session's lock held, as every reach of
        // that face is, so they are reached by one thread at a time (`UnderCoreLock`). The
        // lock is let go of only while a record the step read is handed out, which takes it
        // again for the record's dispatch (`DirectSink`) and calls its callbacks with it let
        // go of. With no other thread nothing else reaches them meanwhile, and nothing is held.
        // The sink holds the lock where it is held from its making, and lets it go once the step
        // is made, before the drains its Pushes put off, which take it themselves.
        let held = if pump.owes_sends(now_us) {
            #[cfg(test)]
            self.takes.group_step_waits.fetch_add(1, Ordering::Relaxed);
            face.group_place()
        } else {
            None
        };
        let super::group::GroupLent {
            step,
            notes,
            records,
        } = pump.lend();
        let mut hand = DirectSink::group(self, records, notes);
        let ended = step.run(&mut hand, router, most, now_us, held);
        #[cfg(feature = "threads")]
        hand.let_go();
        hand.end_records();
        ended
    }

    /// Name each group's input to the read's wait over the session's links again where a read
    /// waited in a group's receive since they were last named (`GroupReceive::rest_input_wait`),
    /// before a wait that names them: each group's row's slot tried, as a read tries every row's
    /// before its wait, and the debt kept for the next wait where another read holds one. A read
    /// that waits in a group's receive again takes the input out again, so the debt is paid only
    /// where the waits change kind, and a session whose reads wait over its links alone, or in the
    /// receive alone, pays nothing.
    #[cfg(feature = "group")]
    fn rest_groups_on_their_input(&self) {
        if !self.groups_rest_owed.swap(false, Ordering::AcqRel) {
            return;
        }
        for (_, row) in self.direct.group_rows() {
            let Some(mut held) = row.try_slot() else {
                self.groups_rest_owed.store(true, Ordering::Release);
                continue;
            };
            #[cfg(test)]
            self.takes
                .group_inputs_rested
                .fetch_add(1, Ordering::Relaxed);
            if let Some(pump) = held.0.rx_mut().group.as_mut() {
                pump.rest_input_wait();
            }
        }
    }

    /// Whether the read owes the session a turn of its own at `now_us`: its bookkeeping
    /// (`Ledger::owes`, what a face's turn looks at first) or a periodic job due. A closed
    /// session is owed the read's end.
    ///
    /// Where the session's due is a word read with nothing held, it is read off that word, which
    /// the step that read the datagram wrote as it let the session go, and which a hold of any
    /// other thread since wrote again (`SessionDue`): a read waiting in a group's receive so asks
    /// once a datagram with no take of the session's lock, as zenoh-pico's read task handles a
    /// datagram with no look at its session's timers, and the word owes a turn wherever the
    /// bookkeeping or a periodic job does.
    #[cfg(feature = "group")]
    fn read_owed(&self, now_us: u64) -> bool {
        #[cfg(feature = "threads")]
        if <LinkWord as RowWordRead>::UNLOCKED {
            return self.closed.load(Ordering::Acquire)
                || self
                    .core
                    .due
                    .due_us(self.epoch_us)
                    .is_none_or(|due_us| now_us >= due_us);
        }
        let Some(held) = self.live() else {
            return true;
        };
        held.0
            .engine
            .ledger
            .owes(now_us, held.0.engine.seen(&held.0.session))
            || held.0.jobs_due_at(now_us).is_some()
    }

    /// Whether a read waiting in a group's receive owes the session a turn at `now_us`
    /// (`Self::read_owed`): what the group's tests ask, so built where they are (`tests::group`).
    #[cfg(all(
        test,
        feature = "std",
        not(wz_round),
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn group_read_owed(&self, now_us: u64) -> bool {
        self.read_owed(now_us)
    }

    /// Owe the groups' inputs to the next wait over the session's links, as a read that waited in
    /// a group's receive owes them (`Self::rest_groups_on_their_input`): what the group's tests
    /// move, so built where they are (`tests::group`).
    #[cfg(all(
        test,
        feature = "std",
        not(wz_round),
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn owe_group_inputs(&self) {
        self.groups_rest_owed.store(true, Ordering::Release);
    }

    /// The open's first turn of each group's row (`Self::row_turn`), which sends the group's
    /// first JOIN, made while the open holds the dial role's slot, so no read of the rows can make
    /// it. A group whose session ended at it (its link did not open) is judged as a join the stack
    /// refused (`Core::group_link_judged`), and so is one whose join the stack refused before its
    /// turn (`Core::group_join_judged`): [`OpenError::Group`] for the first whose judgment ends
    /// the session.
    #[cfg(feature = "group")]
    fn first_group_steps(&self) -> Result<(), OpenError> {
        if !self.joins_groups {
            return Ok(());
        }
        // Each group names the config's row it was joined by.
        let did_not_open = |row| {
            OpenError::Group(EndpointRefusal::new(
                EndpointAt::Group(row),
                Refusal::GroupLinkDidNotOpen,
            ))
        };
        // No face is looked at: each group reads the clock itself and waits in no receive.
        let mut turn = LinkTurn::UNSET;
        let mut walk = RowWalk::new(None, None);
        for (_, row) in self.direct.group_rows() {
            let mut held = row.hold_slot();
            // Read before the turn, whose end of the session lets the group go.
            let named = self.live().and_then(|live| {
                group_at(&live.0.session.faces, &live.0.engine.groups, row.at()).map(GroupFace::row)
            });
            let turned = self.row_turn(
                row,
                &mut held.0,
                &mut walk,
                #[cfg(feature = "threads")]
                None,
                &mut turn,
            );
            if turned.is_none() {
                return Err(named.map_or(OpenError::NoEndpoint, did_not_open));
            }
        }
        Ok(())
    }

    /// When the faces are next due, for the wait a pass of the pump gathers under the session's
    /// lock (`Self::pump_wait`), read as the pass gathers it and by no pass on the read task's
    /// kept set, whose wait the faces' quiet deadlines bound (`Self::pass_on_kept`). A test counts
    /// the readings (`Takes::pass_wait_dues`).
    #[inline(always)]
    fn pass_wait_due(&self) -> u64 {
        #[cfg(test)]
        self.takes.pass_wait_dues.fetch_add(1, Ordering::Relaxed);
        self.wait_due(self.direct.dial())
    }

    /// When the faces are next due, for a wait of a read that holds `_face`'s read slot: as the
    /// rows' read halves hold it where a read may turn several faces.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn wait_due(&self, _face: &DirectFace<L, C>) -> u64 {
        self.faces_due_us()
    }

    /// When the faces are next due, for a wait of a read that holds `face`'s read slot: as its
    /// row's read half holds it, where the dial role's face is the only face, whose read holds
    /// that slot across its wait and writes the due under it.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    #[inline(always)]
    fn wait_due(&self, face: &DirectFace<L, C>) -> u64 {
        face.read.due.earliest_us()
    }

    /// A read's turn of `face`, its read slot held as `slot`, what the read's wait found and no
    /// take told (`RowWalk::untold`) told by the turn's first look: the one turn of every row, out
    /// of line, whether the table holds one face or many, and the open's turn of the dial role's face until its link
    /// is up. Where a pass found faces quiet at `pass`'s reading (`threads`, with `listen` or
    /// `group`) and the face's look is not due (`Self::look_due`), the face is stepped with no
    /// look, read off its row and its facts with nothing of the session held: a face the pass's
    /// wait did not find ready and which holds no input is served by nothing. Otherwise it is
    /// turned whole: a look at the link's life where it is due (`Self::look`), then a step of the
    /// pump unless the look ended the session. Either way a step that moved the link (its session
    /// established, its pump ended, a chain staged) or the life's time coming is looked at in this
    /// turn and not left to the next read. What the turn came to is written in `turn`. `None`
    /// once the session closed.
    ///
    /// A group's row is turned by the same three phases, each choosing its arm by the row's kind:
    /// its look is the group's upkeep and seat (`Self::group_look`), its step the group session's
    /// (`Self::group_step`), and every step is looked at again, which reads an end the step came
    /// to. A group's row is never quiet. `walk` carries the reading of the last face looked at
    /// to the groups' rows past it (`RowWalk::read_us`).
    #[inline(never)]
    fn row_turn(
        &self,
        face: &DirectFace<L, C>,
        slot: &mut RowRead<L, C>,
        walk: &mut RowWalk<'_>,
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))] pass: Option<
            &QuietPass<'_>,
        >,
        turn: &mut LinkTurn,
    ) -> Option<FaceStep> {
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        if let Some(pass) = pass.filter(|pass| {
            face.read.marks.kind() == RowKind::Face && !self.look_due(face, slot, pass)
        }) {
            #[cfg(test)]
            self.takes.quiet_steps.fetch_add(1, Ordering::Relaxed);
            let ready = pass.every
                || face.site.facts().read().holds_input
                || slot
                    .rx()
                    .input_on
                    .is_some_and(|on| pass.ready.contains(&on));
            if ready {
                self.pump_turn(face, slot, pass.now_us, pass.now_ms);
            }
            // A step that ended the pump made the life due at once (`Self::pump_turn`).
            if pass.now_us < face.read.due.life_us() && slot.rx().router().due_ms() == u64::MAX {
                #[cfg(feature = "group")]
                {
                    walk.read_us = Some(pass.now_us);
                }
                return Some(FaceStep::Quiet(slot.rx().input_on));
            }
            #[cfg(test)]
            self.takes.walk_looks.fetch_add(1, Ordering::Relaxed);
            self.face_look(
                face,
                slot,
                walk.untold.take(),
                turn,
                #[cfg(feature = "group")]
                walk,
            )?;
            return Some(FaceStep::Looked);
        }
        self.row_look(face, slot, walk, turn)?;
        match self.row_step(
            face,
            slot,
            turn,
            #[cfg(feature = "group")]
            walk,
        ) {
            RowStep::Still => {}
            RowStep::Moved => {
                #[cfg(test)]
                self.takes.walk_looks.fetch_add(1, Ordering::Relaxed);
                // A port the first look found to be asked is asked once the faces were turned,
                // whatever the second look found; a link the first look brought up was brought up
                // by this turn, which the open returns at.
                #[cfg(feature = "listen")]
                let (accepts, besides) = (turn.accepts, turn.besides);
                let brought_up = turn.brought_up;
                self.face_look(
                    face,
                    slot,
                    None,
                    turn,
                    #[cfg(feature = "group")]
                    walk,
                )?;
                #[cfg(feature = "listen")]
                {
                    turn.accepts |= accepts;
                    turn.besides |= besides;
                }
                turn.brought_up |= brought_up;
            }
            #[cfg(feature = "group")]
            RowStep::Group(ended) => self.group_look(face, slot, walk, Some(ended))?,
        }
        Some(FaceStep::Looked)
    }

    /// The first look of a row's turn (`Self::row_turn`), by the row's kind: a group's
    /// (`Self::group_look`), or a face's, which tells what the read's wait found where no take told
    /// it (`RowWalk::untold`). Counted by kind for a test.
    #[inline(always)]
    fn row_look(
        &self,
        face: &DirectFace<L, C>,
        slot: &mut RowRead<L, C>,
        walk: &mut RowWalk<'_>,
        turn: &mut LinkTurn,
    ) -> Option<()> {
        #[cfg(feature = "group")]
        if face.read.marks.kind() == RowKind::Group {
            #[cfg(test)]
            self.takes.group_row_turns.fetch_add(1, Ordering::Relaxed);
            return self.group_look(face, slot, walk, None);
        }
        #[cfg(test)]
        self.takes.face_turns.fetch_add(1, Ordering::Relaxed);
        self.face_look(
            face,
            slot,
            walk.untold.take(),
            turn,
            #[cfg(feature = "group")]
            walk,
        )
    }

    /// The step of a row's turn (`Self::row_turn`), by the row's kind: a group's session's
    /// (`Self::group_step`), or a face's pump (`Self::pump_turn`) unless its look ended the
    /// session.
    #[inline(always)]
    fn row_step(
        &self,
        face: &DirectFace<L, C>,
        slot: &mut RowRead<L, C>,
        turn: &LinkTurn,
        #[cfg(feature = "group")] walk: &mut RowWalk<'_>,
    ) -> RowStep {
        #[cfg(feature = "group")]
        if face.read.marks.kind() == RowKind::Group {
            return self
                .group_step(face, slot, walk)
                .map_or(RowStep::Still, RowStep::Group);
        }
        if turn.end.is_some() {
            return RowStep::Still;
        }
        let established = established_of(slot);
        self.pump_turn(face, slot, turn.now_us, turn.now_ms);
        // A step that ended the pump made the life due at once (`Self::pump_turn`); one that
        // established the link's session is read by a look of the life.
        if turn.now_us >= face.read.due.life_us() || (!established && established_of(slot)) {
            RowStep::Moved
        } else {
            RowStep::Still
        }
    }

    /// A look at a face's life (`Self::look`), whose reading of the clock the walk carries to a
    /// group's row past the face (`RowWalk::read_us`).
    #[inline(always)]
    fn face_look(
        &self,
        face: &DirectFace<L, C>,
        slot: &mut RowRead<L, C>,
        wait: Option<&IdleWait>,
        turn: &mut LinkTurn,
        #[cfg(feature = "group")] walk: &mut RowWalk<'_>,
    ) -> Option<()> {
        self.look(face, slot, wait, turn)?;
        #[cfg(feature = "group")]
        {
            walk.read_us = Some(turn.now_us);
        }
        Some(())
    }

    /// A look at `face`'s life where it is due (`Self::life_turn`), written in `turn`, and what
    /// it came to carried out (`Self::carry_look`). `None` once the session closed. Out of line:
    /// a turn looks twice where its step moved the link, and the quiet step of a face looks too,
    /// each by a call to this one body rather than a copy of it.
    #[inline(never)]
    fn look(
        &self,
        face: &DirectFace<L, C>,
        slot: &mut RowRead<L, C>,
        wait: Option<&IdleWait>,
        turn: &mut LinkTurn,
    ) -> Option<()> {
        let debt = self.life_turn(face, slot, wait, turn)?;
        self.carry_look(face, turn, debt);
        Some(())
    }

    /// Carry out what the look `turn` of `face` came to, its read slot held by the caller, with
    /// the session's lock let go of: the change of the face's place it owes (`debt`), the tokens
    /// a lost link left to retract and, unless the session ended, the turn of the replay it owes,
    /// after which `turn.brought_up` says whether the link it brought up stands.
    fn carry_look(&self, face: &DirectFace<L, C>, turn: &mut LinkTurn, debt: SiteDebt<L, C>) {
        #[cfg(all(test, feature = "std", feature = "threads"))]
        if debt.is_owed() {
            self.takes.before_owed_pay();
        }
        // What the look changed of the face's place under the session's lock, and could not, is
        // carried out before anything is sent through the place.
        debt.pay(&face.site);
        // A Final left in its row goes at the face's look too, so one whose link had no room is
        // sent again however quiet the faces' input is.
        #[cfg(wz_finals_kept)]
        self.send_finals_owed();
        #[cfg(all(test, feature = "std"))]
        if turn.brought_up {
            self.takes.brought_up();
        }
        // A lost link's tokens go before anything a link brings after the loss, and with a loss
        // that ended the session too.
        #[cfg(feature = "liveliness")]
        if turn.retracts {
            self.hand_lost_tokens();
        }
        if turn.end.is_some() {
            return;
        }
        // The turn goes through the link's wire, its place taken before the session's lock as
        // every operation's send takes it, so the look's lock is let go of first. A turn that
        // ended the link has the life looked at at once.
        let at = face.at();
        #[cfg(test)]
        if turn.replays {
            self.takes.replay_holds.fetch_add(1, Ordering::Relaxed);
        }
        if turn.replays && self.replay_face(at, turn.now_us) == Some(TurnEnd::EndsLink) {
            face.read.due.set_life_us(turn.now_us);
            turn.brought_up = false;
        }
    }

    /// When the earliest face is next due by its life or its pump, as each row's read half holds
    /// it (`DirectFace::wait_due_us`).
    #[cfg(any(feature = "listen", feature = "group"))]
    fn faces_due_us(&self) -> u64 {
        self.direct
            .walked()
            .map(|face| face.wait_due_us(self.epoch_us))
            .min()
            .unwrap_or(u64::MAX)
    }

    /// [`StepReport::next_due_ms`] as a read's wait reads it (`Self::link_wait`): 0 with input held,
    /// else the earliest of the faces' dues and the session's own, the faces' read as the next
    /// read would gather them.
    pub(super) fn next_due_ms(&self) -> u32 {
        if self.holds_input() {
            return 0;
        }
        #[cfg(any(feature = "listen", feature = "group"))]
        let due_us = self.faces_due_us();
        // A reader in the seat serves its faces' dues: nothing more is due here.
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let due_us = {
            let face = self.direct.dial();
            self.seat.sit(&self.core).map_or(u64::MAX, |_seat| {
                let _held = face.hold_slot();
                self.wait_due(face)
            })
        };
        let Some(mut held) = self.live() else {
            return u32::MAX;
        };
        #[cfg(any(feature = "listen", feature = "group"))]
        let due_us = if <LinkWord as RowWordRead>::UNLOCKED {
            due_us
        } else {
            self.direct
                .walked()
                .map(|face| face.word_due_us(self.epoch_us))
                .fold(due_us, u64::min)
        };
        held.0.left_ms(due_us)
    }

    /// What a read waits for, gathered in `room`, the reader's buffer: nothing while a link holds
    /// input it already took from its stack, else, worked out under the session's lock, the links'
    /// input, or the earliest of the faces' deadline `due_us` and the session's, for at most
    /// `most_ms` milliseconds. `None` once the session closed.
    ///
    /// Where `awaits` is given and the wait is on one input, a group's that its step can wait for
    /// in its receive (`GroupFace::awaits`), the wait's time is answered in it, in microseconds.
    ///
    /// `looks`: whether the read looks at the session after the wait, the look that settles a
    /// count a step with no look moved (`Ledger::counts_moved`); such a read's wait is bounded at
    /// nothing while one has moved. The open's wait is followed by a face's turn, whose look is
    /// made only where the life or the ledger is due (`Self::life_turn`): bounded at nothing, it
    /// could come back at once, the world unturned, while the counts stand unsettled.
    fn link_wait(
        &self,
        room: &mut WaitRoom,
        due_us: u64,
        most_ms: u32,
        looks: bool,
        awaits: Option<&mut Option<u64>>,
    ) -> Option<IdleWait> {
        // Each face's read tells its facts outside the session (`SiteFacts`), and the faces'
        // records read the same facts under it: a face found holding input here answers the wait
        // with nothing of the session taken, a wait that is none needing no deadline. A group's
        // datagram taken is the session's to read, under its lock below.
        if self.faces_hold_input() {
            if self.closed.load(Ordering::Acquire) {
                return None;
            }
            #[cfg(test)]
            self.takes.held_input_reads.fetch_add(1, Ordering::Relaxed);
            return Some(IdleWait::None);
        }
        let mut held = self.live()?;
        // A cell word, the confined form's, is read here, under the session's lock alone.
        #[cfg(any(feature = "listen", feature = "group"))]
        let due_us = if <LinkWord as RowWordRead>::UNLOCKED {
            due_us
        } else {
            self.direct
                .walked()
                .map(|face| face.word_due_us(self.epoch_us))
                .fold(due_us, u64::min)
        };
        // Input the link holds is read at once, so no deadline is gathered and the clock is not
        // read for a wait that would be none. What falls due meanwhile is served by the look at
        // the life that follows, which reads the clock whether or not the read waited.
        if held.0.holds_input() {
            #[cfg(test)]
            self.takes.held_input_reads.fetch_add(1, Ordering::Relaxed);
            return Some(IdleWait::None);
        }
        // Marked as a holder that holds no send, so a droppable publish that finds the session
        // held for the wait tries it again at once (`LinkRooms::for_held`).
        let _waiting = SendingOn::enter(&self.sending_on, Holder::Waiting);
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        let most_ms = if looks
            && held
                .0
                .engine
                .ledger
                .counts_moved(held.0.engine.seen(&held.0.session))
        {
            0
        } else {
            most_ms
        };
        #[cfg(not(all(feature = "threads", any(feature = "listen", feature = "group"))))]
        let _ = looks;
        #[cfg(test)]
        if self
            .takes
            .moves_at_waits
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                left.checked_sub(1)
            })
            .is_ok()
        {
            let core = &mut held.0;
            core.engine
                .transport
                .links
                .places_mut(&mut core.session.faces);
        }
        let wait = held.0.idle_wait(room, due_us, most_ms);
        // A wait on one group's input, with the session's wake beside it or not, is made in the
        // group's receive, one system call a datagram and no turn of the session between them.
        #[cfg(feature = "group")]
        let mut wait = wait;
        #[cfg(feature = "group")]
        if let (Some(awaits), IdleWait::Input { on, ms, .. }) = (awaits, &mut wait) {
            let core = &held.0;
            if let Some(most) =
                super::group::awaited_alone(on, *ms, core.wake_left_to_groups(), |only| {
                    core.engine.groups.joins().any(|group| group.awaits(only))
                })
            {
                *awaits = Some(u64::from(most) * 1000);
            }
        }
        #[cfg(not(feature = "group"))]
        let _ = awaits;
        Some(wait)
    }

    /// Whether a face the read may turn holds input its link already took from its stack, as the
    /// face's read last told it (`DirectFace::tell_facts`), read with nothing of the session
    /// held. A test may have every read find it so (`Takes::input_held`).
    #[inline(always)]
    fn faces_hold_input(&self) -> bool {
        #[cfg(test)]
        if self.takes.input_held.load(Ordering::Relaxed) {
            return true;
        }
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.direct
                .walked()
                .any(|face| face.site.facts().read().holds_input)
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            self.direct.dial().site.facts().read().holds_input
        }
    }

    /// Whether the session holds input its next read takes at once, with no wait: input a face's
    /// link took from its stack and has not read through, or input its links hold that the
    /// session's own wait counts as there (`TransportState::holds_input`). What a program that
    /// steps the session reads to know a step now has work, and a simulated world whether the
    /// session rests. Input still in the links' stack is the stack's to tell.
    pub fn holds_input(&self) -> bool {
        self.faces_hold_input() || self.live().is_some_and(|held| held.0.holds_input())
    }

    /// Whether a face's link owes its stack the rest of a frame it was handed, as its writers last
    /// told the face's facts (`SiteFacts::owes_write`), read with nothing of the session held.
    /// With [`Self::holds_input`], what a simulated world reads to tell whether the session rests.
    pub fn owes_write(&self) -> bool {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.direct
                .walked()
                .any(|face| face.site.facts().owes_write())
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            self.direct.dial().site.facts().owes_write()
        }
    }

    /// A look at the link's life under the session's lock, what the read's `wait` found told first
    /// when this look is the one to tell it: what the link brings is
    /// told to the life and its effects carried out, with the session's bookkeeping, when the
    /// link brings something, the life or the ledger is due, or the Router holds a chain past its
    /// deadline. What it came to is written in `turn`, and the change of the face's send place
    /// it owes is handed back, for the caller to pay once the lock is let go of. `None` once the
    /// session closed.
    fn life_turn(
        &self,
        face: &DirectFace<L, C>,
        slot: &mut RowRead<L, C>,
        wait: Option<&IdleWait>,
        turn: &mut LinkTurn,
    ) -> Option<SiteDebt<L, C>> {
        let mut held = self.live()?;
        let core = &mut held.0;
        // The read's last step of the link, made with nothing of the session held, may have ended
        // its session: the face no longer stands from here on. Read off the read's own handle on
        // the link's actions, so the look lends nothing of the face's send place.
        core.end_closed_facts(face.at(), established_of(slot), end_cause_of(slot));
        if let Some(wait) = wait {
            self.tell_found(core, wait);
        }
        let now_us = core.now_us();
        let now_ms = core.engine.session_time.ms_at(now_us);
        // What the look changes of the face's send place and finds held by a send.
        let mut debt = SiteDebt::NONE;
        let input = self.look_input(
            face,
            core,
            #[cfg(feature = "threads")]
            slot,
            now_us,
            #[cfg(feature = "threads")]
            &mut debt,
        );
        let chains_due = now_ms >= slot.rx().router().due_ms();
        // The life moves on only by what the link brings or at its own time: a link that is up
        // and brings nothing is not looked at for the rest of the bookkeeping.
        let moves_link = input != LinkInput::Tick || now_us >= face.read.due.life_us();
        // Why the session ended at this look, where it did.
        let mut end = None;
        let mut replays = false;
        // Whether this look brought the link up, which owes its peer the replay's first turn.
        let mut brought_up = false;
        if moves_link
            || chains_due
            || core
                .engine
                .ledger
                .owes(now_us, core.engine.seen(&core.session))
        {
            #[cfg(test)]
            core.engine.services.set(core.engine.services.get() + 1);
            if chains_due {
                slot.rx_mut().router_mut().sweep(now_ms);
            }
            core.sweep_gets(now_us);
            // A get the sweep timed out is handed out by the delivery after the read.
            #[cfg(feature = "query")]
            self.note_ended_gets(&core.session);
            let moved = if moves_link {
                #[cfg(test)]
                core.engine.link_polls.set(core.engine.link_polls.get() + 1);
                self.drive_link(face, core, slot, input, now_us, &mut debt)
            } else {
                Ok(())
            };
            match moved {
                // A link the look brought up is owed the replay's first turn, and a paced
                // replay the turn that is due, on the replay's own clock (`Self::turn_replay`).
                // A look that owes neither holds no face's send place: a droppable publish on
                // another thread would find it held and be dropped.
                Ok(()) => {
                    let record = core
                        .engine
                        .transport
                        .links
                        .face_mut(&mut core.session.faces, face.at());
                    replays = record.as_ref().is_some_and(|record| {
                        record.brought_up || record.replay.turn_due(now_us / 1000)
                    });
                    brought_up =
                        record.is_some_and(|record| core::mem::take(&mut record.brought_up));
                }
                Err(why) => {
                    self.end_with_links();
                    end = Some(why);
                }
            }
            // What the peers declared moved only where a face's tables were written since the
            // listeners were last read.
            let written = core.session.matching.written();
            if core.session.matching.moved(written) {
                self.read_matching(core);
            }
            // A life standing by is not at rest: it dials again once no other face holds its
            // node, which only a look at it reads.
            #[cfg(any(feature = "listen", feature = "group"))]
            let record = core.session.faces.face(face.at());
            #[cfg(any(feature = "listen", feature = "group"))]
            let place = core.session.faces.get(face.at());
            #[cfg(any(feature = "listen", feature = "group"))]
            face.read.marks.set_rests(
                face.read.due.life_us() == u64::MAX
                    && records_of(slot).is_none()
                    && record.is_none_or(|row| row.opened.is_none())
                    && slot.rx().router().due_ms() == u64::MAX
                    && place.is_none_or(|place| {
                        matches!(place.row.life.phase(), LinkPhase::Idle | LinkPhase::Closed)
                    })
                    && record.is_none_or(|row| !matches!(row.link, Link::Dialing(_))),
            );
            core.engine.settle_ledger(&mut core.session);
        }
        let jobs_due_ms = core.jobs_due_at(now_us);
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        {
            let settled = if end.is_some() {
                Err(NotQuiet::Ended)
            } else if brought_up {
                Err(NotQuiet::BroughtUp)
            } else if jobs_due_ms.is_some() {
                Err(NotQuiet::JobsDue)
            } else {
                Ok(())
            };
            let judged = Self::quiet_until(face, core, slot, now_us, settled, debt.is_owed());
            #[cfg(test)]
            if let Err(why) = judged {
                self.takes.not_quiet(why);
            }
            face.read.marks.mark_quiet(judged.ok());
        }
        *turn = LinkTurn {
            #[cfg(feature = "liveliness")]
            retracts: core.session.faces.retracting(),
            now_us,
            now_ms,
            jobs_due_ms,
            replays,
            brought_up,
            end,
            // A port whose time to be listened on again came is listened on where ports are asked.
            #[cfg(feature = "listen")]
            accepts: core.engine.transport.links.ports_to_ask()
                || core.engine.transport.links.port_due_again(now_us).is_some(),
            #[cfg(feature = "listen")]
            besides: core.besides_due().is_some(),
            #[cfg(feature = "listen")]
            rested: core.session.faces.get(face.at()).is_some_and(|place| {
                let life = &place.row.life;
                life.open_settled() && !matches!(life.phase(), LinkPhase::Up | LinkPhase::Held)
            }),
        };
        Some(debt)
    }

    /// When a quiet read of `face` ends, judged at its look under the session's lock `core`, its
    /// read slot held as `slot`, the look's reading of the clock `now_us`, whether the look owes a
    /// change of the face's send place (`place_owed`), and `settled`, what the look still owes
    /// the face (an end, a bring-up, a job due), if anything: the first term the
    /// face fails ([`NotQuiet`]) where it is not quiet. A quiet face's link is up and established,
    /// with no dial, no opened link and no change of its send place owed, and gives a wait of its
    /// own; no chain is staged in its Router, and the bookkeeping owes nothing, a replay's next
    /// turn among it. A port to ask is not the face's: the pass whose look found it asks it after
    /// its turns (`LinkTurn::accepts`), and one still to ask owes the session a look
    /// (`Core::quiet_due_ms`), which turns the faces whole at the next pass. What the link
    /// currently holds, owes or waits for (`WireLook`) is not judged here: the step after this
    /// look changes it, and each quiet step and each kept wait made again read it
    /// anew from the face's facts, stepping input the link holds and turning whole a face that
    /// owes a write or waits for a buffer (`Self::row_turn`, `Self::kept_pass`). Judged
    /// here, a look made before the step that read the link's last unit would leave the face
    /// unquiet with no look to come before the face's own due. Until then a read steps the
    /// face with no look (`Self::row_turn`), and the deadline is the earliest of the
    /// bookkeeping's due, the next job and the session's wait bound, which keeps every latency a
    /// look has. The face's own due is not read here: the step after this look moves the pump's,
    /// and each quiet step reads it from the row (`Self::row_turn`).
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    fn quiet_until(
        face: &DirectFace<L, C>,
        core: &Core<L, C>,
        slot: &RowRead<L, C>,
        now_us: u64,
        settled: Result<(), NotQuiet>,
        place_owed: bool,
    ) -> Result<u64, NotQuiet> {
        settled?;
        #[cfg(feature = "liveliness")]
        let retracting = core.session.faces.retracting();
        #[cfg(not(feature = "liveliness"))]
        let retracting = false;
        let lone_link = core.session.faces.place(face.at()).is_some_and(|place| {
            matches!(place.row.life.phase(), LinkPhase::Up)
                && place
                    .face
                    .link
                    .wire()
                    .is_some_and(|wire| wire.input_wait().is_some())
        });
        let first_failed = [
            (place_owed, NotQuiet::PlaceOwed),
            (retracting, NotQuiet::Retracting),
            (!lone_link, NotQuiet::LinkNotUp),
            (
                core.session
                    .faces
                    .face(face.at())
                    .is_some_and(|record| record.opened.is_some()),
                NotQuiet::Opened,
            ),
            (face.end.over(), NotQuiet::Over),
            (
                slot.rx().router().due_ms() != u64::MAX,
                NotQuiet::ChainStaged,
            ),
            (!established_of(slot), NotQuiet::NotEstablished),
            (core.engine.ledger.owed(), NotQuiet::LedgerOwed),
            (
                now_us >= core.engine.ledger.next_due_us(),
                NotQuiet::LedgerDue,
            ),
            (
                core.engine
                    .ledger
                    .counts_moved(core.engine.seen(&core.session)),
                NotQuiet::CountsMoved,
            ),
        ]
        .into_iter()
        .find_map(|(failed, why)| failed.then_some(why));
        if let Some(why) = first_failed {
            return Err(why);
        }
        let bound_us =
            now_us.saturating_add(u64::from(core.engine.config.idle_wait_ms).saturating_mul(1000));
        #[cfg(feature = "ticker")]
        let bound_us = core
            .engine
            .tickers
            .next_due_ms()
            .map_or(bound_us, |due_ms| bound_us.min(due_ms.saturating_mul(1000)));
        Ok(bound_us.min(core.engine.ledger.next_due_us()))
    }

    /// Step the pump with nothing of the session held: the units of input its link holds, the
    /// Router lent for them, with its own bookkeeping after the first of them when it is due or
    /// owes what was asked of it from outside, so its lease is judged after what its peer sent
    /// last. A step that took nothing serves the pump, which tells its session of a link that is
    /// gone. A pump that ended has its life looked at by the next look, at once. The link's send
    /// part is not held for the step: a send a callback of a record makes inside it, or another
    /// thread makes meanwhile, holds that part itself.
    fn pump_turn(
        &self,
        face: &DirectFace<L, C>,
        slot: &mut RowRead<L, C>,
        now_us: u64,
        now_ms: u64,
    ) {
        // Read before the step, which writes what the link owes its stack beside the sends.
        let mark = face.site.facts().write_mark();
        let Some(PumpStep {
            ended,
            due_us,
            took,
        }) = self.walk_pump(slot, face.read.due.pump_us(), now_us, now_ms)
        else {
            return;
        };
        face.tell_facts(slot, mark, took);
        if ended {
            face.end.ended.store(true, Ordering::Release);
            face.read.due.set_life_us(now_us);
        }
        face.read.due.set_pump_us(due_us);
        // What the step wrote of what its links owed may have given a slot back, which a blocking
        // send waiting with nothing held looks at now.
        #[cfg(all(wz_plans, wz_behind_waiters))]
        self.plans.ring();
        // What the step wrote of what its links owed may have freed the room a Final left in its
        // row lacked, and the step's records may have left some: sent now, nothing of the session
        // held.
        #[cfg(wz_finals_kept)]
        self.send_finals_owed();
    }

    /// Send again each Final its link had no room for, left in its query's row
    /// (`FinalHolds::take_unsent`), on the link's share kept for what the session itself must
    /// send (`send_final_reserved`): under its face's send place, the session's lock taken only to
    /// read that the place still holds the session the query came on. A Final whose place holds
    /// another session since is let go of and counted as dropped (`QueryPlane::note_stale`), as
    /// a reply there is; one its link still has no room for stays for the next walk, made after
    /// the next step of a face or look at its life. Nothing is read where no Final was left
    /// unsent since the last walk (`QueryPlane::take_unsent_note`).
    #[cfg(wz_finals_kept)]
    #[inline(never)]
    pub(super) fn send_finals_owed(&self) {
        if !self.plane.take_unsent_note() {
            return;
        }
        // Each Final its link refused is kept leaving until the walk is over, so the walk takes
        // every other one once and none twice.
        let mut refused: wz_session_core::bounded::BoundedVec<
            wz_session_core::query_plane::UnsentFinal,
            { wz_session_core::caps::MAX_PENDING_FINALS },
            wz_session_core::bounded::Static,
        > = wz_session_core::bounded::BoundedVec::new_static();
        while let Some(unsent) = self.plane.with_holds(|holds| holds.take_unsent()) {
            match self.send_unsent_final(&unsent) {
                Some(false) => {
                    if let Err(full) = refused.push(unsent) {
                        // Past what the walk keeps: told unsent at once, for the next walk.
                        let unsent = full.0;
                        self.plane
                            .with_holds(|holds| holds.unsent_left(&unsent, false));
                        break;
                    }
                }
                Some(true) => self
                    .plane
                    .with_holds(|holds| holds.unsent_left(&unsent, true)),
                None => {
                    self.plane.note_stale();
                    self.plane
                        .with_holds(|holds| holds.unsent_left(&unsent, true));
                }
            }
        }
        if !refused.is_empty() {
            self.plane.with_holds(|holds| {
                for unsent in refused.iter() {
                    holds.unsent_left(unsent, false);
                }
            });
            self.plane.note_unsent();
        }
    }

    /// Send `unsent` on the link of the face its query came by, under the face's send place:
    /// whether the link took it, `None` where the place holds another session than the one the
    /// query came on, or no link.
    #[cfg(wz_finals_kept)]
    fn send_unsent_final(
        &self,
        unsent: &wz_session_core::query_plane::UnsentFinal,
    ) -> Option<bool> {
        let face = self.direct.get(unsent.place())?;
        // SAFETY: as in `Self::hold_faces`: the Final reaches the send part only as the link's
        // actions, a borrow of the hold that ends before it.
        let mut send = unsafe { face.site.hold_send() };
        // Read under the face's place, which keeps the link it holds, then the session's lock,
        // as every operation takes them; the Final is sent with the lock let go of.
        if !self.live()?.0.answers_unsent(unsent) {
            return None;
        }
        let wire = send
            .as_mut()
            .and_then(|send| send.tx())
            .and_then(|tx| tx.wire())?;
        Some(send_final_reserved(
            &wire.actions,
            unsent.rid(),
            unsent.qos(),
        ))
    }

    /// The walk of the pump `slot` holds at `now_us` (`now_ms` on its session's epoch), due at
    /// `due_us` by its face's row (`FaceRead::walk_beside`): `Due` where that time came or
    /// something was asked of its session from outside, `Resume` otherwise, the row's Router lent
    /// to the receive for each unit it takes (`LinkRx`). Whether the pump ended, when it is due next and
    /// whether the walk took a unit of the link's input (`PumpStep`); `None` while no pump is
    /// written.
    fn walk_pump(
        &self,
        slot: &mut RowRead<L, C>,
        due_us: u64,
        now_us: u64,
        now_ms: u64,
    ) -> Option<PumpStep> {
        let input = if now_us >= due_us || pump_of(slot)?.owes_out_of_band() {
            ReadInput::Due
        } else {
            ReadInput::Resume
        };
        let read = slot;
        let before = read.taken();
        let walked = read.walk_beside(input, now_ms, |records| {
            records
                .as_mut()
                .map(|records| DirectSink::link(self, records))
        })?;
        let taken = read.taken().wrapping_sub(before);
        #[cfg(test)]
        self.takes.pump_reads.fetch_add(taken, Ordering::Relaxed);
        // SAFETY: the records are held exactly while the pump is written in its place, and the
        // walk, which they were handed to, leaves them held.
        let pump = unsafe { read.rx_mut().pump.assume_init_mut() };
        let due_us = pump.due_ms(now_ms).map_or(u64::MAX, |due_ms| {
            now_us.saturating_add(due_ms.saturating_sub(now_ms).saturating_mul(1000))
        });
        Some(PumpStep {
            ended: walked == Walked::Ended,
            due_us,
            took: taken != 0,
        })
    }

    /// The look at the face's life (`link_life::look`): `input` told at `now_us`, its effects
    /// carried out with what the read holds of the face's link (`FaceLook` over `DirectIo`), then
    /// when the life is next to be looked at noted in the face's row. `Err` with why the last
    /// endpoint came to no link when the life ends the session. Out of line: the open's first
    /// input and each look at the life carry the effects out through one body.
    #[inline(never)]
    fn drive_link(
        &self,
        face: &DirectFace<L, C>,
        core: &mut Core<L, C>,
        slot: &mut RowRead<L, C>,
        input: LinkInput,
        now_us: u64,
        debt: &mut SiteDebt<L, C>,
    ) -> Result<(), OpenError> {
        // A close is told to the life by the slot alone, which lets go of what it holds itself
        // (`DirectFace::let_go`): no input told here asks for that.
        let Core {
            engine: half,
            session,
            ..
        } = core;
        let at = face.at();
        let mut io = DirectIo {
            engine: self,
            face,
            slot,
            debt,
            half,
        };
        // The life's next look is the wake its last answer named, none for a face with no
        // record: the wait-set entry is written from the answer, with no second ask of the life.
        match session.look(at, input, now_us, &mut io) {
            Ok(wake_us) => {
                face.read.due.set_life_us(wake_us.unwrap_or(u64::MAX));
                Ok(())
            }
            Err(SessionEnded) => {
                face.read.due.set_life_us(u64::MAX);
                let refusal = io
                    .half
                    .transport
                    .links
                    .face_mut(&mut session.faces, at)
                    .and_then(|record| record.refusal.take());
                Err(walk_ended(refusal))
            }
        }
    }

    /// Dispatch the declaration `record` of the face `records` reads to every plane under the
    /// hold `held`, then, with the hold let go of, hand `news`, its peer token, to each liveliness
    /// subscriber it reaches, one call at a time (`tokens`).
    #[cfg(feature = "liveliness")]
    fn tell_declaration<X: RecordActions>(
        &self,
        mut held: LiveCore<'_, L, C>,
        records: &RecordsLent<'_, X>,
        record: &InPlaceRecord<'_, '_>,
        news: Option<&wz_session_core::declare::liveliness_subscriber::TokenNews>,
    ) {
        self.dispatch_record(&mut held, records, record);
        drop(held);
        if let Some(news) = news {
            self.hand_peer_token(news, false);
        }
    }

    /// Dispatch `event`, an event of the face `records` reads that is no record, under the hold
    /// `held`, and note in that same hold a get whose last leg a Final of it ended
    /// (`Self::note_ended_gets`). The delivery after the event hands the get out, not a later
    /// look at the face, which a face that brings nothing more may not make before the get's
    /// deadline.
    #[inline(always)]
    fn dispatch_records<X: RecordActions>(
        &self,
        held: &mut LiveCore<'_, L, C>,
        records: &RecordsLent<'_, X>,
        event: IterationEvent<'_, '_>,
    ) {
        records.dispatch(&mut held.0.hand(), event);
        #[cfg(feature = "query")]
        self.note_ended_gets(&held.0.session);
    }

    /// [`Self::dispatch_records`] for one record of the face `records` reads, lent where its
    /// frame lies: handed to the planes its kind names under the hold `held`.
    #[inline(always)]
    fn dispatch_record<X: RecordActions>(
        &self,
        held: &mut LiveCore<'_, L, C>,
        records: &RecordsLent<'_, X>,
        record: &InPlaceRecord<'_, '_>,
    ) {
        records.dispatch_record(&mut held.0.hand(), record);
        #[cfg(feature = "query")]
        self.note_ended_gets(&held.0.session);
    }

    /// What a look at the life of `face` reads at `now_us` (`DirectFace::next_input`); where a
    /// placement owed the made link its handshake and the last link's actions went since, the
    /// handshake begun now through the face's read slot held as `slot`, and what it came to,
    /// which the life waits for with its dial made (`LinkInput::HandshakeBegun` or
    /// `HandshakeRefused`), what that placing changes of the face's place owed in `debt`. A
    /// handshake is owed only where a send on another thread may hold the face's place
    /// (`threads`), so a build of one thread hands neither.
    fn look_input(
        &self,
        face: &DirectFace<L, C>,
        core: &mut Core<L, C>,
        #[cfg(feature = "threads")] slot: &mut RowRead<L, C>,
        now_us: u64,
        #[cfg(feature = "threads")] debt: &mut SiteDebt<L, C>,
    ) -> LinkInput {
        #[cfg(feature = "threads")]
        if !face.actions_placed.load(Ordering::Acquire)
            && core
                .session
                .faces
                .face(face.at())
                .is_some_and(|record| record.handshake_owed)
        {
            let input = self.begin_handshake(face, &mut core.engine, &mut core.session, slot, debt);
            #[cfg(test)]
            if core
                .session
                .faces
                .face(face.at())
                .is_some_and(|record| !record.handshake_owed)
            {
                self.takes
                    .owed_handshakes_begun
                    .fetch_add(1, Ordering::Relaxed);
            }
            return input;
        }
        face.next_input(core, now_us)
    }

    /// Begin the handshake of the link the last dial made: what the life is told of it. What the
    /// placing changes of the face's send place and finds held is owed in `debt`.
    fn begin_handshake(
        &self,
        face: &DirectFace<L, C>,
        half: &mut EngineHalf<L, C>,
        session: &mut SessionState<FaceRec<C, L>>,
        slot: &mut RowRead<L, C>,
        debt: &mut SiteDebt<L, C>,
    ) -> LinkInput {
        // The last link's actions still placed in the row, its parts owed to a place a send
        // holds: the made link waits with its handshake owed, the life told nothing, its dial
        // made and its next look at once (`Self::look_input`).
        #[cfg(feature = "threads")]
        let (dropped, owed) = face.owes_placing(slot);
        #[cfg(feature = "threads")]
        debt.owe(dropped);
        // The face's place found once: its record says whether the handshake is owed and holds
        // the made link, its row names the endpoint the life stands at.
        let place = half
            .transport
            .links
            .place_mut(&mut session.faces, face.at());
        #[cfg(feature = "threads")]
        if owed {
            if let Some(place) = place {
                place.face.handshake_owed = true;
            }
            #[cfg(test)]
            self.takes.handshakes_owed.fetch_add(1, Ordering::Relaxed);
            return LinkInput::Tick;
        }
        let Some(place) = place else {
            return LinkInput::HandshakeRefused(Refused::Endpoint);
        };
        #[cfg(feature = "threads")]
        {
            place.face.handshake_owed = false;
        }
        let Some((opened, named)) = place.face.opened.take() else {
            return LinkInput::HandshakeRefused(Refused::Endpoint);
        };
        // The endpoint is the one the life's row names unless the dial named one apart: the life
        // stands at the dial that made the link until its handshake is told begun.
        let endpoint = DialEndpoint::of(place.row.life.endpoint_row(), named);
        // The last link goes first, its place emptied or owed its emptying; the placing's own
        // change of the place stands for that one once it is made.
        debt.owe(face.drop_recorded_link(session, slot));
        match self.place_link_session(
            face,
            &mut Halves {
                engine: &mut *half,
                session: &mut *session,
            },
            slot,
            opened,
            SessionRole::Initiator,
            Some(&endpoint),
        ) {
            Ok(placed) => {
                debt.owe(placed);
                LinkInput::HandshakeBegun
            }
            Err(refused) => {
                let why = match refused {
                    TransportRefusal::EntropyUnavailable => Refused::Fatal,
                    TransportRefusal::NoTask(_) => Refused::Task,
                    _ => Refused::Endpoint,
                };
                if let Some(record) = half.transport.links.face_mut(&mut session.faces, face.at()) {
                    record.refusal = Some(refused);
                }
                LinkInput::HandshakeRefused(why)
            }
        }
    }

    /// The session of the link `opened`, run in `role` and dialled to or taken on `endpoint`,
    /// built in the face's place for it and held by the face's link in its handshake, the row's
    /// last link let go of by the caller first (`DirectFace::drop_link`): the change of the face's
    /// send place the placing owes, which stands for the one that drop owed. Never inlined, for
    /// the stack: what is built here lies in this frame alone.
    #[inline(never)]
    fn place_link_session(
        &self,
        face: &DirectFace<L, C>,
        halves: &mut Halves<'_, L, C>,
        slot: &mut RowRead<L, C>,
        opened: OpenedLink<L::Pump, LinkCount>,
        role: SessionRole,
        endpoint: Option<&DialEndpoint>,
    ) -> Result<SiteDebt<L, C>, TransportRefusal> {
        let half = &mut *halves.engine;
        let session = &mut *halves.session;
        // The made link's actions are written in the row's room, which the last link's left: a
        // dial's placing owes its handshake while they are placed (`Self::begin_handshake`), and a
        // taken link's row holds none: the look that let its last link go paid what it owed the
        // place as it ended (`Self::carry_look`).
        #[cfg(feature = "threads")]
        debug_assert!(
            !face.actions_placed.load(Ordering::Acquire),
            "a link is placed only once the last one's actions went"
        );
        face.end.ready();
        let params = half.link_params()?;
        // The face's record at the slot's row names the face its link's session dispatches to.
        let face_id = face.face_id(session).ok_or(TransportRefusal::NoEndpoint)?;
        #[cfg(any(feature = "listen", feature = "group"))]
        let held_face = HeldFace::new(face.at(), face_id);
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let held_face = HeldFace::new(0, face_id);
        let end = face.end_handle();
        // The link's session is made under the session's lock, its pump in the row's receive
        // column, which the read that makes it holds.
        let (place, lend) = slot.rx_mut().placing();
        let mut calls = LinkMaking::<FaceRec<C, L>> {
            #[cfg(any(feature = "queryable", feature = "shared-key-ids", wz_round))]
            session: &mut *session,
            #[cfg(not(any(feature = "queryable", feature = "shared-key-ids", wz_round)))]
            session: core::marker::PhantomData,
            face: held_face,
            #[cfg(feature = "shared-key-ids")]
            reads_key_ids: false,
            #[cfg(feature = "shared-key-ids")]
            limits: resolve_limits(&half.config),
        };
        let placed = half.transport.place_wire(
            &mut calls,
            opened,
            OpenedAs {
                face: face_id,
                role,
                endpoint,
            },
            WireMaking {
                params,
                local: &half.local,
                entropy: &mut half.entropy,
                clock: &half.session_time,
                timeouts: half.config.timeouts,
            },
            PumpPlace {
                place,
                end,
                lend,
                // SAFETY: the row lies where it was made for the session's life, longer than any
                // link it holds, and the word is written by the link it is lent to, as its form
                // allows (`RowWord`); a link let go of may still have it read anew (a close's
                // re-arm), which costs the next wait a read, and a read reads it only while the
                // row's link is established (`DirectFace::word_due_us`).
                #[cfg(any(feature = "listen", feature = "group"))]
                due: Some(unsafe {
                    wz_session_core::due_word::DueLend::new(NonNull::from(&face.due_word.0))
                }),
                #[cfg(not(any(feature = "listen", feature = "group")))]
                due: None,
                // Every send of the link's session resolves it through the face's gate, which the
                // drop of the last link retired.
                gate: &face.gate.0,
                // The room holds no actions: the last link's went with its parts, dropped by the
                // drop of the link above or, owed, before this placing was made.
                actions: face.actions.place(),
            },
        )?;
        let PlacedWire {
            wire,
            dispatch,
            pump: _,
            held: link_cell,
        } = placed;
        slot.rx_mut().placed = link_cell.as_ref().map(RowCell::place);
        #[cfg(feature = "shared-key-ids")]
        let reads_key_ids = calls.reads_key_ids;
        #[cfg(not(feature = "shared-key-ids"))]
        let reads_key_ids = false;
        // What the face's set is told of its link, before the link carries anything.
        half.link_tables(&mut *session, held_face, reads_key_ids);
        *slot.beside_mut() = Some(dispatch);
        #[cfg(any(feature = "listen", feature = "group"))]
        face.read.marks.set_rests(false);
        // No publish whose take came before is sent on the link the place is given now: the zero
        // goes ahead of the link, which a publish finds only with the place held.
        #[cfg(wz_face_places)]
        face.up_at_take.store(0, Ordering::Relaxed);
        // The face's record holds the wire's waits, read once here, and no handle.
        let (input, room) = (wire.input_wait(), wire.room_wait());
        // A stack whose waits are registrations takes the link's input once, for the link's life
        // (`LinkWaits::attach`): its reads then take what completed rather than gather the link's
        // wait each pass. One that gathers its waits takes nothing here.
        if let Some(on) = input {
            wz_runtime_coop::session_drive::LinkWaits::attach(half.rooms.waits(), on);
        }
        #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
        {
            slot.rx_mut().input_on = input;
        }
        #[cfg(any(feature = "resource-snapshot", feature = "link-facts"))]
        let count = KernelCount(wire.actions.clone());
        // The place held no parts from the drop of the last link; the wire goes in whole, as the
        // parts' making takes it, the parts made where the place keeps them, and what was owed to
        // the last link is let go of (`FaceSite::hold_made`).
        let carried = OnThisThread(PartsMade {
            wire,
            placed: PlacedActions::of(face),
            held: link_cell,
        });
        let debt = SiteDebt::fill(&face.site, move || {
            FaceHeld::gather(move || DirectParts::holding(carried.get()))
        });
        // A pump not stepped yet is due at once: the read that placed it sends its first frame,
        // and the next wait, the open's too, is none.
        face.read.due.set_pump_us(0);
        // SAFETY: the site lies in its face, which stays where it lies for the engine's life: in
        // its row of the faces' table, inline in the engine's fixed place or lent from the
        // session's arena (`FaceSlots`). The session's state, which holds this handle, reaches the
        // site only while the engine stands (its drop ends the links before the face goes), and
        // the handle does nothing in its own drop but let go of the count it keeps.
        let wire = unsafe { FaceAt::new(&face.site, face.end_handle(), input, room) };
        #[cfg(any(feature = "resource-snapshot", feature = "link-facts"))]
        let wire = wire.counted_by(count);
        half.transport
            .links
            .put_link(&mut session.faces, face.at(), Link::Wire(wire));
        Ok(debt)
    }

    /// The turn of the replay a look at the life owed the link of the face at `at` that is up
    /// (`LinkTurn::replays`), told through `legs` at `now_us`: the next turn of a paced replay
    /// when one is due, else the whole of it in one lap, which a look owes only the link it brought
    /// up. What the turn left of the link: a turn the replay is given up on ends the link, as a
    /// build whose links are tasks ends it.
    fn turn_replay(
        &self,
        core: &mut Core<L, C>,
        at: usize,
        now_us: u64,
        legs: &mut Legs<'_, C, L>,
    ) -> TurnEnd {
        if core
            .session
            .faces
            .place(at)
            .and_then(|place| place.face.up(place.row))
            .is_none()
        {
            return TurnEnd::Kept;
        }
        let end = core
            .engine
            .transfer(&mut core.session, at, now_us / 1000, legs);
        if end == TurnEnd::EndsLink {
            core.engine
                .transport
                .links
                .abort_link(&core.session.faces, at);
        }
        end
    }

    /// Make the read's row of the face table's place `at` before the place takes a face, at the
    /// place's first face or its group's join; a session of its dial role's face alone holds that
    /// row from the open. Whether the row is made.
    pub(super) fn make_row(&self, core: &Core<L, C>, at: usize) -> bool {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            make_face_row(&self.direct, at, || core.face_router()).is_some()
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            let _ = (core, at);
            true
        }
    }

    /// Take the connections that wait on the ports the session listens on, each as a face of its
    /// own: a free row of the face table under the session's lock (`Core::take_face`), then the
    /// link's session made in that row's place (`Self::take_link`). Called with no face's slot
    /// held. A connection the session takes no face for is closed unread; none is taken while the
    /// handshakes under way are as many as the session takes at once, and those wait on their
    /// port (`Core::hold_ports_while_handshaking`). The ports whose time to be listened on again
    /// came are listened on first (`Core::listen_again`). A port whose open under way was refused
    /// is judged as the open judges one (`Core::port_refused`), held or not: `Err` when that ends
    /// the session, which a handle reads closed from then on.
    #[cfg(feature = "listen")]
    fn accept_links(&self) -> Result<(), SessionClosed> {
        let mut port = 0;
        let mut again = true;
        loop {
            let (opened, endpoint, at) = {
                let Some(mut held) = self.live() else {
                    return Ok(());
                };
                let core = &mut held.0;
                let now_us = core.now_us();
                if core::mem::take(&mut again) && core.listen_again(now_us).is_err() {
                    self.end_with_links();
                    return Err(SessionClosed);
                }
                // A hold keeps connections on their port, not the refusal of a port's open from
                // its judgement: a held port answers `Idle` and the walk goes on to the next one.
                core.hold_ports_while_handshaking();
                let Some(taken) = core.engine.transport.next_accepted(&mut port) else {
                    return Ok(());
                };
                let (opened, endpoint, row) = match taken {
                    Ok(taken) => taken,
                    Err(refused) => {
                        if core.port_refused(refused, now_us).is_err() {
                            self.end_with_links();
                            return Err(SessionClosed);
                        }
                        continue;
                    }
                };
                // Where the tables take their memory on use, the face's row is made at its place's
                // first face, before the place takes it: a link the allocator has no room for is
                // closed unread, as one past `max_faces` is.
                let Some(at) = core.take_face(row, |core, at| self.make_row(core, at)) else {
                    continue;
                };
                (opened, endpoint, at)
            };
            self.take_link(at, opened, endpoint);
        }
    }

    /// Make the session of `opened`, a link taken on a port for `endpoint`, in the place of the
    /// face the face table gave the row `at`, in the acceptor's role: the face's place taken first,
    /// then the session's lock, and the face's life begun as a taken link's, its handshake run by
    /// the face's read from here on and given up at its deadline. The face's read slot is taken in
    /// the reader's seat, which the read that takes the link sits in. A row with no place and a
    /// link whose session is not made take the face out again, the link closed unread.
    #[cfg(feature = "listen")]
    fn take_link(
        &self,
        at: usize,
        opened: OpenedLink<L::Pump, LinkCount>,
        endpoint: Option<DialEndpoint>,
    ) {
        let Some(face) = self.direct.get(at) else {
            self.drop_taken(at);
            return;
        };
        let mut held = face.hold_slot();
        let slot = &mut held.0;
        // What the making owes the face's place, paid once the session is let go of.
        let mut debt = SiteDebt::NONE;
        {
            let Some(mut live) = self.live() else {
                return;
            };
            let core = &mut live.0;
            // The row's last link goes first, its place emptied or owed its emptying; the placing's
            // own change of the place stands for that one once it is made.
            debt.owe(face.drop_recorded_link(&core.session, slot));
            let placed = self.place_link_session(
                face,
                &mut Halves {
                    engine: &mut core.engine,
                    session: &mut core.session,
                },
                slot,
                opened,
                SessionRole::Acceptor,
                endpoint.as_ref(),
            );
            if let Ok(made) = placed {
                debt.owe(made);
                self.direct.hold_face(at, true);
                let now_us = core.now_us();
                if let Some(place) = core.session.faces.get_mut(at) {
                    // A taken link's handshake asks for nothing of the session: its answer is
                    // when the life is next to be looked at.
                    face.read.due.set_life_us(
                        place
                            .row
                            .life
                            .input(LinkInput::Taken, now_us)
                            .wake_at()
                            .unwrap_or(u64::MAX),
                    );
                }
            } else {
                core.engine.remove_face(&mut core.session, at);
            }
        }
        // What the making owed the face's place is carried out with the session let go of.
        debt.pay(&face.site);
    }

    /// Take out the face at `at` the face table gave a connection whose place was not reached.
    #[cfg(feature = "listen")]
    fn drop_taken(&self, at: usize) {
        if let Some(mut live) = self.live() {
            let core = &mut live.0;
            core.engine.remove_face(&mut core.session, at);
        }
    }

    /// `f` on the session's state, with every face's send place held before the session's lock,
    /// in the order of the face table, each by a hold that waits for another send that holds it
    /// now (never for a read's step, which does not hold it): a send to any face under both
    /// neither waits nor is owed, and the session's lock is never held while a place is waited
    /// for. Faces are taken in one order by every operation, and a publish holds one at a time
    /// (`Self::on_face_legs`), so no two holders wait on each other. A
    /// place that holds no link is not held, and its face is reached by a try, as no send is owed
    /// a face with no link. `f` runs in the caller's own body, as an operation of the dial role's
    /// face alone does. `None` once the session is closed. Where the build writes plans, every
    /// operation decides through one (`Self::planned_with`), and only the tests take this hold.
    #[cfg(all(wz_face_places, any(not(wz_plans), all(test, feature = "std"))))]
    #[inline(always)]
    pub(super) fn live_on_link<U>(
        &self,
        f: impl FnOnce(&mut Core<L, C>, LinkTxOf<'_, C, L>) -> U,
    ) -> Option<U> {
        // Matched where `Self::hold_faces` wrote it, not moved out of its `Option`, as the dial
        // role's hold is: each operation's body would otherwise copy the whole hold.
        let mut held = self.hold_faces();
        let (core, tx) = held.as_mut()?.parts();
        Some(f(core, tx))
    }

    /// The send place of each face that holds a link, in the order of the face table, each held
    /// by a hold that waits for another send that holds it now and kept in its face under the
    /// hold's mark, then the session's lock: what an operation holds where each face keeps its own
    /// place. `None` once the session is closed, the places let go of first.
    ///
    /// The rows tried are those a read walks (`PumpRows::walked`): a row past the last that holds
    /// a face or a group holds no link an operation sends on, and its place is tried by nothing,
    /// where a try of each cost a critical section a row.
    ///
    /// The walk and the take of the session's lock are two steps, and a face may come up between
    /// them: its link placed in a place the walk found empty (or in a row past the walk), and its
    /// handshake completed by the read, while the operation waited for the lock. Its place is then
    /// not kept, and a send to it would be a try, which another sender holding the place (a
    /// publish's leg, another operation's hold) makes fail, and a declaration told to every face
    /// that is up would miss that one for good, its replay having run before the declaration was
    /// made. A face comes up only under the session's lock (`DirectIo::bring_up`), counted there,
    /// so the count read before the walk and again under the lock says whether one came up
    /// between: when it did, the lock and every place are let go of and the faces walked again, in
    /// the table's order. Every face that is up under the lock was then up before the walk, its
    /// link's parts in its place, so the walk kept it.
    // Out of line: every operation but a publish holds the faces through this one body.
    #[cfg(all(wz_face_places, any(not(wz_plans), all(test, feature = "std"))))]
    #[inline(never)]
    fn hold_faces(&self) -> Option<FacesHeld<'_, L, C>> {
        loop {
            // Acquire, against the release of the count as a face comes up: a face counted by now
            // has its link's parts in its place, which the walk below then finds.
            let up_before = self.faces_brought_up.load(Ordering::Acquire);
            let faces = FacesMark::new(self);
            for face in self.direct.walked() {
                #[cfg(all(test, feature = "std"))]
                self.takes.place_keeps.fetch_add(1, Ordering::Relaxed);
                // SAFETY: `face.site` is the place of the face `face.kept` lies in, which lies in
                // the engine's place until the engine drops; `faces` lets go of every hold it
                // marked in its drop, on this thread, before its borrow of the faces ends; and an
                // operation reaches a link's send part only as `LinkTx`, a shared borrow of the
                // hold that ends before it (`FacesHeld::parts`).
                unsafe { face.kept.keep(&face.site, faces.mark) };
            }
            #[cfg(all(test, feature = "std"))]
            self.takes.faces_walked();
            let core = self.live()?;
            // Counted under the lock this hold now has, so the read is ordered by it.
            if self.faces_brought_up.load(Ordering::Relaxed) == up_before {
                return Some(FacesHeld {
                    core: ManuallyDrop::new(core),
                    faces: ManuallyDrop::new(faces),
                });
            }
            #[cfg(all(test, feature = "std"))]
            self.takes
                .faces_walked_again
                .fetch_add(1, Ordering::Relaxed);
            // The session's lock first, then the places, as `FacesHeld` lets them go.
            drop(core);
            drop(faces);
        }
    }

    /// Take the send place of every face whose link is up, in the order of the face table, each by
    /// a try that waits for nothing, and keep each hold across the program's calls for the calling
    /// thread (`TransmitKept`): a send of another thread then finds each link held, as one behind
    /// a slow writer does. A place another send holds is tried again after a millisecond's sleep,
    /// `most_ms` sleeps in all; once they are spent every place taken is let go of and the take
    /// answers busy. No session's lock is held meanwhile, so a holder of a place that waits for the
    /// session is never waited on.
    #[cfg(wz_transmit_hold)]
    pub(super) fn keep_transmit(&self, most_ms: u32) -> Result<(), TransmitHoldRefused> {
        if self.closed.load(Ordering::Acquire) {
            return Err(TransmitHoldRefused::Closed);
        }
        let me = wz_platform::os::current_word();
        if self
            .transmit_holder
            .compare_exchange(0, me, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(TransmitHoldRefused::AlreadyHeld);
        }
        let mut sleeps = most_ms;
        for face in self.direct.walked() {
            loop {
                // SAFETY: `face.site` is the place of the face `face.transmit` lies in, which lies
                // in the engine's place until the engine drops; `me` is this thread's word, and
                // the hold reaches nothing of the link.
                match unsafe { face.transmit.try_keep(&face.site, me) } {
                    Lend::Lent(()) | Lend::Empty => break,
                    Lend::Held if sleeps > 0 => {
                        sleeps = sleeps.saturating_sub(1);
                        wz_platform::os::sleep_ms(1);
                    }
                    Lend::Held => {
                        self.let_go_transmit_of(me);
                        return Err(TransmitHoldRefused::Busy);
                    }
                }
            }
        }
        Ok(())
    }

    /// Let go of the hold [`Self::keep_transmit`] kept, from the thread that took it.
    #[cfg(wz_transmit_hold)]
    pub(super) fn let_go_transmit(&self) -> Result<(), TransmitHoldRefused> {
        let me = wz_platform::os::current_word();
        match self.transmit_holder.load(Ordering::Acquire) {
            0 if self.closed.load(Ordering::Acquire) => Err(TransmitHoldRefused::Closed),
            0 => Err(TransmitHoldRefused::NoneHeld),
            holder if holder != me => Err(TransmitHoldRefused::OtherThread),
            _ => {
                self.let_go_transmit_of(me);
                Ok(())
            }
        }
    }

    /// Let go of every face's place the thread whose word is `me` keeps, in the reverse of the
    /// order they were taken in, then of the claim of the hold.
    #[cfg(wz_transmit_hold)]
    fn let_go_transmit_of(&self, me: usize) {
        for face in self.direct.iter().rev() {
            face.transmit.let_go(me);
        }
        self.transmit_holder.store(0, Ordering::Release);
    }

    /// The turn of the replay the look owed the face at `at` (`Self::turn_replay`), made once the
    /// look let go of the session's lock, through the hold every operation takes. `None` once the
    /// session is closed.
    #[cfg(not(wz_plans))]
    fn replay_face(&self, at: usize, now_us: u64) -> Option<TurnEnd> {
        self.live_on_link(|core, tx| self.turn_replay(core, at, now_us, &mut Legs::now(tx, None)))
    }

    /// The turn of the replay the look owed the face at `at` (`Self::turn_replay`), decided into a
    /// plan and written to the face after the session's lock, as an operation's legs are. A build
    /// that reaches no pace tells the whole sequence in one lap, which no plan's room holds
    /// (`Self::lap_on_its_place`). `None` once the session is closed.
    #[cfg(wz_plans)]
    fn replay_face(&self, at: usize, now_us: u64) -> Option<TurnEnd> {
        if !ReplayPacing::REACHABLE {
            return self.lap_on_its_place(at, now_us);
        }
        self.planned(|core, legs| self.turn_replay(core, at, now_us, legs))
    }

    /// The lap of the replay of the face at `at` where the build reaches no pace: the whole of the
    /// sequence in one turn, told under the face's own send place and then the session's lock, as
    /// zenoh-pico's reopen holds its transmit lock across all of it. No other face's place is held,
    /// so no other face waits on this one's link. `None` once the session is closed.
    #[cfg(wz_plans)]
    #[inline(never)]
    fn lap_on_its_place(&self, at: usize, now_us: u64) -> Option<TurnEnd> {
        let face = self.direct.get(at)?;
        // SAFETY: as in `Self::hold_faces`: the lap reaches the send part only as `LinkTx`, a
        // shared borrow of the hold that ends before it.
        let mut send = unsafe { face.site.hold_send() };
        let wire = send
            .as_mut()
            .and_then(|send| send.tx())
            .and_then(|tx| tx.wire());
        let tx = FaceTx {
            #[cfg(wz_face_places)]
            held: Held::Alone {
                at,
                face: &face.end,
                wire,
            },
            #[cfg(not(any(feature = "listen", feature = "group")))]
            wire,
        };
        let mut live = self.live()?;
        Some(self.turn_replay(&mut live.0, at, now_us, &mut Legs::now(tx, None)))
    }

    /// Tell every face whose link is up everything the session holds again, as a link that has
    /// just come up is told: each face's replay begun under one take of the session's lock, then
    /// each face's first turn made as a look's is (`Self::replay_face`). The count of faces whose
    /// first turn did not give their replay up. `None` once the session is closed.
    #[cfg(wz_plans)]
    pub(super) fn redeclare_faces(&self) -> Option<usize> {
        let (now_us, begun) = {
            let mut live = self.live()?;
            let core = &mut live.0;
            let now_us = core.engine.clock.now_us();
            let mut begun = 0usize;
            for at in 0..core.session.faces.places() {
                let up = core
                    .session
                    .faces
                    .place(at)
                    .is_some_and(|place| place.face.up(place.row).is_some());
                if up {
                    core.engine
                        .start_replay(&mut core.session, at, now_us / 1000);
                    begun = begun.saturating_add(1);
                }
            }
            (now_us, begun)
        };
        let given_up = (0..self.direct.len())
            .filter(|&at| self.replay_face(at, now_us) == Some(TurnEnd::EndsLink))
            .count();
        Some(begun.saturating_sub(given_up))
    }

    /// `decide` on the session's state under its lock, into the plan of a slot of the session's
    /// room taken first (`plan::PlanRoom::take`, which waits for one while every slot is taken),
    /// the plan's legs written to each face once the lock is let go of (`Self::write_plan`): no
    /// face's send place is held across the decision, nor across another face's write. The send
    /// places of the groups' rows are held across it, before the lock, as a group's sends are made
    /// there. `None` once the session is closed.
    // Inlined whole, as `Self::live_on_link` is, around the two bodies every operation shares:
    // the slot and the hold taken before the decision, and the plan written after it.
    #[cfg(wz_plans)]
    #[inline(always)]
    pub(super) fn planned<U>(
        &self,
        decide: impl FnOnce(&mut Core<L, C>, &mut Legs<'_, C, L>) -> U,
    ) -> Option<U> {
        self.planned_with(None, decide)
    }

    /// [`Self::planned`] of an operation with a message of its own, `own`, which `decide` tells
    /// the faces it chooses (`Legs::own`) and the plan's write writes to each of them.
    #[cfg(wz_plans)]
    #[inline(always)]
    pub(super) fn planned_with<U>(
        &self,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
        decide: impl FnOnce(&mut Core<L, C>, &mut Legs<'_, C, L>) -> U,
    ) -> Option<U> {
        let mut planning = self.begin_plan()?;
        let decided = {
            let (core, mut legs) = planning.parts();
            decide(core, &mut legs)
        };
        self.finish_plan(planning, own);
        Some(decided)
    }

    /// [`Self::planned`] of an operation whose declaration fails whole where a link refuses it
    /// (`Core::announce_whole`), and whether a write refused it after the lock: the operation's
    /// to take back, as it does one refused under the lock.
    #[cfg(wz_plans)]
    #[inline(always)]
    pub(super) fn planned_whole<U>(
        &self,
        decide: impl FnOnce(&mut Core<L, C>, &mut Legs<'_, C, L>) -> U,
    ) -> Option<(U, bool)> {
        let mut planning = self.begin_plan()?;
        let decided = {
            let (core, mut legs) = planning.parts();
            decide(core, &mut legs)
        };
        let refused = self.finish_plan(planning, None);
        Some((decided, refused))
    }

    /// A slot of the session's room, taken first (`plan::PlanRoom::take`, which waits for one
    /// while every slot is taken), then what a decision holds (`Self::hold_for_plan`), and the
    /// legs it writes into: what an operation decides through. `None` once the session is closed.
    #[cfg(wz_plans)]
    #[inline(never)]
    fn begin_plan(&self) -> Option<Planning<'_, L, C>> {
        let slot = self.plans.take(OnFull::Block(None), || 0)?;
        let held = self.hold_for_plan()?;
        Some(Planning {
            engine: self,
            slot,
            held,
        })
    }

    /// The decision `planning` made is done: its hold let go of, the session's lock first, then
    /// its legs written (`Self::write_plan`), then its slot given back: whether a write refused
    /// the declaration the plan fails whole (`PlanSlot::refused_whole`).
    #[cfg(wz_plans)]
    #[inline(never)]
    fn finish_plan(
        &self,
        planning: Planning<'_, L, C>,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
    ) -> bool {
        let Planning { slot, held, .. } = planning;
        drop(held);
        self.write_plan(&slot, own);
        slot.refused_whole()
    }

    /// What a decision into a plan holds where each face keeps its own send place: the place of
    /// each group's row, in the order of the face table, then the session's lock. No face's place
    /// is held: its leg is written after the lock. `None` once the session is closed.
    #[cfg(all(wz_plans, wz_face_places))]
    #[inline(never)]
    fn hold_for_plan(&self) -> Option<FacesHeld<'_, L, C>> {
        let rows = FacesMark::new(self);
        #[cfg(feature = "group")]
        for (_, row) in self.direct.group_rows() {
            // SAFETY: as in `Self::hold_faces`, for the row's place alone.
            unsafe { row.kept.keep(&row.site, rows.mark) };
        }
        let core = self.live()?;
        Some(FacesHeld {
            core: ManuallyDrop::new(core),
            faces: ManuallyDrop::new(rows),
        })
    }

    /// What a decision into a plan holds where the dial role's face is the only face: the
    /// session's lock alone, the face's leg written after it.
    #[cfg(all(wz_plans, not(any(feature = "listen", feature = "group"))))]
    fn hold_for_plan(&self) -> Option<PlanHeld<'_, L, C>> {
        self.live().map(PlanHeld)
    }

    /// Write the legs of the plan in `slot` to each face: each under that face's own send place,
    /// at its ticket's turn. A face whose place another sender holds is passed over and come back
    /// to, and so is one not at its turn; only when every face left is one of those does the writer
    /// wait: for the first held place's sender, or, with none held, on the session's one wait
    /// object until a ticket advances (`plan::PlanRoom::wait_moved`). A face whose link had no
    /// room for the rest of its leg has the leg step aside, its turn passed on
    /// (`plan::FaceLegs::step_aside`), and is waited for with every place let go of, until its
    /// wait is spent (`Self::wait_for_leg_room`), and written again. The session's reader waits
    /// for no room: its wait is spent at once, as the room its links lack is made by the reads of
    /// peers that may be waiting for this reader's own. Returns once every leg is written.
    #[cfg(wz_plans)]
    #[inline(never)]
    fn write_plan(&self, slot: &PlanSlot<'_>, own: Option<&dyn SendTo<C, SinkOf<L>>>) {
        // Whether the plan's wait for room is spent, and when it is.
        #[cfg(feature = "tx-probe")]
        let mut spent = false;
        #[cfg(not(feature = "tx-probe"))]
        let spent = false;
        #[cfg(feature = "tx-probe")]
        let mut deadline_us: Option<u64> = None;
        loop {
            match self.write_pass(slot, own, spent) {
                LegsLeft::None => return,
                LegsLeft::Held(at) => {
                    if let Some(face) = self.direct.get(at) {
                        self.write_leg_waiting(face, at, slot, own, spent);
                    }
                }
                LegsLeft::NotAtTurn => {
                    let _ = self
                        .plans
                        .wait_moved(|| self.any_at_turn(slot).then_some(()), || None);
                }
                // The session's reader is never left a leg for want of room
                // (`Self::write_leg_on`), so only a sender that may wait comes here.
                #[cfg(feature = "tx-probe")]
                LegsLeft::NoRoom => {
                    spent = self.wait_for_leg_room(slot, &mut deadline_us);
                }
            }
        }
    }

    /// Wait for a face's room with nothing of the session and no face's place held: for the links
    /// that owe their stacks to take bytes, or, where droppable sends of other threads would take
    /// the slots it waits for, for a slot given back (`CoopEngine::wait_room_rung`), within the
    /// plan's wait, then have every link write what it owes, so a slot its stack took the bytes of
    /// is free again. The wait is the one a publish
    /// that may not be dropped makes (`blocking_wait_us`), counted from the first time the plan
    /// found no room and held in `deadline_us`. Whether it is spent; a closed session's is.
    #[cfg(all(wz_plans, feature = "tx-probe"))]
    #[cold]
    #[inline(never)]
    fn wait_for_leg_room(&self, slot: &PlanSlot<'_>, deadline_us: &mut Option<u64>) -> bool {
        // The faces whose legs stepped aside are marked as waited on for the wait, so a
        // droppable send of another thread does not take the room it is for (`BehindWaiters`).
        #[cfg(wz_behind_waiters)]
        let aside = {
            let mut aside = DroppedOn::none(0);
            for (at, face) in self.direct.slots().enumerate() {
                if face.is_some_and(|face| face.legs.is_aside(slot.at())) {
                    aside.insert(at);
                }
            }
            aside
        };
        #[cfg(wz_behind_waiters)]
        let _marked = self.rooms.waiting_on(&aside);
        #[cfg(not(wz_behind_waiters))]
        let _ = slot;
        let Some(core) = self.live() else {
            return true;
        };
        let now_us = core.0.now_us();
        let deadline = *deadline_us.get_or_insert_with(|| {
            now_us.saturating_add(blocking_wait_us(
                core.0.engine.config.tx_queue.wait_before_close_us,
                core.0.engine.config.lease_ms,
            ))
        });
        #[cfg(all(feature = "listen", not(wz_behind_waiters)))]
        let waits = SlotWaits::owing(
            core.0
                .engine
                .transport
                .links
                .owing_waits(&core.0.session.faces),
        );
        drop(core);
        let left_us = deadline.saturating_sub(now_us);
        // Woken by a slot given back, and looked at again past a tick (`Self::wait_room_rung`).
        #[cfg(wz_behind_waiters)]
        if left_us > 0 {
            self.wait_room_rung(&aside, left_us);
        }
        #[cfg(not(wz_behind_waiters))]
        {
            #[cfg(feature = "listen")]
            let waited = left_us > 0 && self.wait_unheld(&waits, left_us);
            #[cfg(not(feature = "listen"))]
            let waited = false;
            // A link that names nothing to wait on owes no stack: what holds its room is a frame
            // another sender is building, which goes out within that sender's call.
            if left_us > 0 && !waited {
                sleep_ms(1);
            }
        }
        let Some(core) = self.live() else {
            return true;
        };
        #[cfg(feature = "listen")]
        core.0
            .engine
            .transport
            .links
            .write_owed_now(&core.0.session.faces);
        let spent = core.0.now_us() >= deadline;
        drop(core);
        // What the links wrote of what they owed may have given slots back.
        #[cfg(wz_behind_waiters)]
        self.plans.ring();
        spent
    }

    /// Write each leg of the plan in `slot` whose face is at its turn and whose send place is free
    /// now, its link asked for room as `spent` says (`Self::write_leg_on`): what is left. A face
    /// whose place another sender holds is waited for before one whose link had no room, which
    /// is waited for before a turn.
    #[cfg(wz_plans)]
    fn write_pass(
        &self,
        slot: &PlanSlot<'_>,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
        spent: bool,
    ) -> LegsLeft {
        let mut left = LegsLeft::None;
        for (at, face) in self.direct.slots().enumerate() {
            let Some(face) = face else {
                continue;
            };
            let Some(leg) = face.legs.leg(slot.at()) else {
                continue;
            };
            // A leg that stepped aside for want of room is written at no turn.
            if !face.legs.at_turn(leg) && !face.legs.is_aside(slot.at()) {
                if left == LegsLeft::None {
                    left = LegsLeft::NotAtTurn;
                }
                continue;
            }
            match self.write_leg_now(face, at, slot, own, spent) {
                LegWrite::Written => {}
                LegWrite::Held => {
                    if !matches!(left, LegsLeft::Held(_)) {
                        left = LegsLeft::Held(at);
                    }
                }
                #[cfg(feature = "tx-probe")]
                LegWrite::NoRoom => {
                    if matches!(left, LegsLeft::None | LegsLeft::NotAtTurn) {
                        left = LegsLeft::NoRoom;
                    }
                }
            }
        }
        left
    }

    /// Whether a face the plan in `slot` still has a leg to is at its turn, or writes it at no
    /// turn ([`plan::FaceLegs::step_aside`]).
    #[cfg(wz_plans)]
    fn any_at_turn(&self, slot: &PlanSlot<'_>) -> bool {
        self.direct.iter().any(|face| {
            face.legs
                .leg(slot.at())
                .is_some_and(|leg| face.legs.at_turn(leg) || face.legs.is_aside(slot.at()))
        })
    }

    /// Write the leg of the plan in `slot` to `face`, the face at place `at`, by a try of its send
    /// place, its link asked for room as `spent` says (`Self::write_leg_on`): what it came to.
    #[cfg(wz_plans)]
    fn write_leg_now(
        &self,
        face: &DirectFace<L, C>,
        at: usize,
        slot: &PlanSlot<'_>,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
        spent: bool,
    ) -> LegWrite {
        let lent = face.site.try_lend(|parts| {
            let mark = face.site.facts().write_mark();
            let stopped = {
                // SAFETY: as in `Self::hold_faces`: the leg reaches the send part only as the
                // link's actions, a borrow of the lend that ends before it, and what it sends is
                // the plan's.
                let wire = unsafe { parts.parts_mut() }.tx().wire();
                self.write_leg_on(face, at, slot, wire, own, spent)
            };
            face.site.tell_written(mark, parts);
            stopped
        });
        let wrote = match lent {
            Lend::Lent(stopped) => LegWrite::of(stopped),
            Lend::Empty => LegWrite::of(self.write_leg_on(face, at, slot, None, own, spent)),
            Lend::Held => LegWrite::Held,
        };
        // A leg written, or one that stepped aside for want of room, passed the face's turn on.
        if wrote != LegWrite::Held {
            self.plans.ring();
        }
        wrote
    }

    /// Write the leg of the plan in `slot` to `face`, the face at place `at`, under its send place,
    /// waiting only for that face's sender, its link asked for room as `spent` says
    /// (`Self::write_leg_on`). A leg its link had no room for steps aside and is written by the
    /// plan's next pass.
    #[cfg(wz_plans)]
    #[inline(never)]
    fn write_leg_waiting(
        &self,
        face: &DirectFace<L, C>,
        at: usize,
        slot: &PlanSlot<'_>,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
        spent: bool,
    ) {
        // SAFETY: as in `Self::write_leg_now`, of the hold.
        let mut send = unsafe { face.site.hold_send() };
        let wire = send
            .as_mut()
            .and_then(|send| send.tx())
            .and_then(|tx| tx.wire());
        let _ = self.write_leg_on(face, at, slot, wire, own, spent);
        drop(send);
        // Written or stepped aside, the leg passed the face's turn on.
        self.plans.ring();
    }

    /// Write the leg of the plan in `slot` to `face`, the face at place `at`, through `wire`, the
    /// wire its send place holds, which the caller holds, then pass the face's turn on. A leg
    /// decided on a link the face holds no more writes nothing, nor does a face whose place holds
    /// no wire now: the face's next link is told everything by its replay. A declaration the link
    /// refuses is left to the face's replay (`Self::leg_refused`).
    ///
    /// The link is asked for room once and waited for by no send (`RoomAsk::Tries`), the place
    /// being held: a wait under it would hold up the read of the face, which takes the place to
    /// answer its peer. An entry the link has no room for is left in the leg with every later one,
    /// the leg stepping aside (`FaceLegs::step_aside`), and the write answers `true`: the writer
    /// waits for room with the place let go of and writes the rest (`Self::write_plan`). Once that wait is
    /// `spent`, the link is asked once more (`RoomAsk::Spent`) and an entry with no room is its
    /// message's congestion past its wait, which the session's `tx-expiry-keeps-session` policy
    /// settles.
    #[cfg(wz_plans)]
    fn write_leg_on(
        &self,
        face: &DirectFace<L, C>,
        at: usize,
        slot: &PlanSlot<'_>,
        wire: Option<&WireOf<C, L>>,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
        spent: bool,
    ) -> bool {
        // Read with the place held: a refusal on the face leaves entries of the leg untold, under
        // the place (`Self::leg_refused`).
        let planned = face.legs.leg(slot.at());
        let leg = planned.filter(|leg| face.legs.on_its_link(*leg));
        // The operation's own message is told its outcome on the face whatever it is, a leg
        // written on no link among them, so an operation that asked the face takes it back.
        let own = own.map(|own| Noted {
            own,
            took: core::cell::Cell::new(false),
        });
        let noted = own.as_ref().map(|own| own as &dyn SendTo<C, SinkOf<L>>);
        // The entries of the leg this write leaves for want of room, and those the session's reader
        // gave up for it.
        let mut left = 0u16;
        #[cfg(feature = "tx-probe")]
        let mut given_up = 0u16;
        #[cfg(not(feature = "tx-probe"))]
        let given_up = 0u16;
        if let (Some(leg), Some(wire)) = (leg, wire) {
            #[cfg(test)]
            {
                let index = self.takes.legs_counted.fetch_add(1, Ordering::Relaxed);
                if let Some(word) = self.takes.legs_written.get(index) {
                    word.store(
                        ((at as u64) << 32) | u64::from(leg.ticket),
                        Ordering::Relaxed,
                    );
                }
            }
            // A test may have the face's link refuse what the leg tells it, the link kept.
            #[cfg(test)]
            let refused_by_test =
                self.takes.refuse_own_at.load(Ordering::Relaxed) == at.wrapping_add(1);
            #[cfg(not(test))]
            let refused_by_test = false;
            #[cfg(feature = "tx-probe")]
            let before = wire.actions.set_room_ask(if spent {
                RoomAsk::Spent
            } else {
                RoomAsk::Tries
            });
            #[cfg(not(feature = "tx-probe"))]
            let _ = spent;
            let (refused, stopped) = if refused_by_test {
                (None, 0)
            } else {
                write_entries(slot.plan(), leg.entries, &wire.actions, noted)
            };
            #[cfg(feature = "tx-probe")]
            wire.actions.set_room_ask(before);
            left = stopped;
            // The session's reader waits for no room, as the room its links lack is made by the
            // reads of peers that may be waiting for this reader's own: what the link had no room
            // for is refused as a link refuses it, the face's replay telling its declarations
            // again, and no leg is left to wait for. The session is kept.
            #[cfg(feature = "tx-probe")]
            let for_room = if left != 0 && self.seat.sits_here() {
                let gave_up = if refused.is_none() {
                    refused_for_room(slot.plan(), leg.entries, left)
                } else {
                    None
                };
                given_up = core::mem::take(&mut left);
                gave_up
            } else {
                None
            };
            #[cfg(not(feature = "tx-probe"))]
            let for_room = None;
            for refused in refused.into_iter().chain(for_room) {
                if refused.whole {
                    slot.note_refused_whole();
                }
                self.leg_refused(face, at, slot.at(), refused);
            }
        } else {
            #[cfg(test)]
            self.takes.legs_off_link.fetch_add(1, Ordering::Relaxed);
        }
        // Told once its entry is written: an entry left for room is told by the write that sends
        // it, and the entries a write of part of the leg sent are no more the leg's. An entry the
        // reader's write gave up for room was not taken, whatever its send answered.
        let own_told =
            own.is_some() && planned.is_some_and(|leg| tells_own(slot.plan(), leg.entries & !left));
        if let Some(own) = own.filter(|_| own_told) {
            let took = own.took.get() && !tells_own(slot.plan(), given_up);
            own.own.told(at, took);
        }
        #[cfg(feature = "tx-probe")]
        if left != 0 {
            face.legs.step_aside(slot.at(), left);
            return true;
        }
        face.legs.written(slot.at());
        false
    }

    /// The link of `face`, the face at place `at`, refused a declaration of the leg of slot
    /// `slot`, under the face's send place, which the caller holds: under the session's lock, taken
    /// after it as the locks' order has it, the face's replay goes back to the declaration's place,
    /// and its next turn is due as the pace's answer to a refusal says, or the link ends where the
    /// pace gives the replay up. Each other slot's leg to the face leaves its declarations at or
    /// past that place, and a Final, to the replay too, so the face is told in one order; its
    /// retractions are written as they are. Where a refusal excludes
    /// (`declaration-refusal-excludes`) the face leaves the view and its link ends, as one that
    /// refused under the lock does (`Core::excluded_at_write`), unless the refused declaration is
    /// the one the operation fails whole, which goes back with the refusal. The face is marked due and the
    /// reader woken, so the turn is made. A declaration that went since it was decided is told
    /// again by nothing.
    #[cfg(wz_plans)]
    #[cold]
    #[inline(never)]
    fn leg_refused(&self, face: &DirectFace<L, C>, at: usize, slot: usize, refused: LegRefused) {
        // A build that reaches no pace forgets a refused live declaration, as it always has: it
        // keeps no replay to put back, and its laps are told under the face's place, not planned.
        // Where a refusal excludes, the refusing link ends all the same.
        if !ReplayPacing::REACHABLE && !cfg!(feature = "declaration-refusal-excludes") {
            return;
        }
        let Some(mut live) = self.live() else {
            return;
        };
        let core = &mut live.0;
        let excluded = !refused.whole_refused && !refused.for_room && core.excluded_at_write(at);
        let place = refused
            .row
            .and_then(|row| core.held_place(row))
            .filter(|_| ReplayPacing::REACHABLE);
        let Some(place) = place else {
            if excluded {
                self.end_refusing(face, at, live);
            }
            return;
        };
        let mut owes_final = refused.owes_final;
        for other in (0..self.plans.slots_held()).filter(|&other| other != slot) {
            let Some(leg) = face.legs.leg(other) else {
                continue;
            };
            // SAFETY: the leg stands, so its plan's holder has not passed this face's turn on, which
            // it does under the face's place the caller holds; its decision wrote it under the
            // session's lock, held here.
            let Some(plan) = (unsafe { self.plans.plan_of(other) }) else {
                continue;
            };
            let mut untold = 0u16;
            for index in (0..plan::PLAN_ENTRIES).filter(|index| leg.entries & (1 << index) != 0) {
                let Some(entry) = plan.entry(index) else {
                    continue;
                };
                let replayed = entry.told.is_declaration()
                    && entry
                        .row
                        .is_none_or(|row| core.held_place(row).is_none_or(|at| at >= place));
                if replayed || entry.told.is_final() {
                    owes_final |= entry.told.is_final();
                    untold |= 1 << index;
                }
            }
            face.legs.leave_untold(other, untold);
        }
        let now_ms = core.engine.clock.now_us() / 1000;
        let ends = core.refused_at_write(at, place, refused.told, owes_final, now_ms);
        if excluded || ends == TurnEnd::EndsLink {
            self.end_refusing(face, at, live);
            return;
        }
        core.engine.ledger.owe();
        drop(live);
        self.wake_face(face);
    }

    /// End the link of `face`, the face at place `at`, which refused a change at a plan's write
    /// (`Self::leg_refused`), under the session's lock `live` holds, which is let go of before
    /// the face is marked due and the reader woken.
    #[cfg(wz_plans)]
    #[cold]
    #[inline(never)]
    fn end_refusing(&self, face: &DirectFace<L, C>, at: usize, mut live: LiveCore<'_, L, C>) {
        let core = &mut live.0;
        core.engine
            .transport
            .links
            .abort_link(&core.session.faces, at);
        core.engine.ledger.owe();
        drop(live);
        self.wake_face(face);
    }

    /// Mark `face` due and wake the reader, so the face's turn is made.
    #[cfg(wz_plans)]
    fn wake_face(&self, face: &DirectFace<L, C>) {
        face.read.due.lower_pump_us(0);
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
    }

    /// Number the take of a publish that holds `core`, and mark each face whose link is up and
    /// that `reach` takes the publish to with that number (`DirectFace::up_at_take`): the faces
    /// the publish's legs go to, read once under the take that decides it (`Self::put_on_faces`),
    /// as a column of the face table.
    #[cfg(wz_face_places)]
    pub(super) fn mark_faces_up(&self, core: &Core<L, C>, reach: Reach<'_>) -> u64 {
        let take = self.next_put();
        for (at, _) in core.up_wires_on(reach) {
            if let Some(face) = self.direct.get(at) {
                face.up_at_take.store(take, Ordering::Relaxed);
            }
        }
        take
    }

    /// The faces' legs of a publish whose take is numbered `take` (`Self::put_on_faces`): `leg`
    /// on each face that take found up (`Self::mark_faces_up`), in the order of the face table,
    /// under a hold of the face's send place taken as [`Self::live_on_link`] takes each and let go
    /// of before the next face's is taken, so no thread holds two faces' places and a face that
    /// waits holds up no other. A droppable publish's place is tried (`Self::try_leg`). `leg`
    /// reaches the held face alone, with nothing of the session held. A face the take did not find
    /// up, one at rest among them, is passed over and its place not tried; a face whose place holds
    /// no parts, or a link it was given after the take, is not handed to `leg`. A pass made again
    /// for the faces `again` names passes over every other. What the last leg that failed came
    /// to, else `Ok(0)`.
    #[cfg(wz_face_places)]
    #[inline(always)]
    pub(super) fn on_face_legs(
        &self,
        droppable: bool,
        take: u64,
        again: Option<&DroppedOn>,
        leg: &mut impl FnMut(LinkTxOf<'_, C, L>) -> Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        let mut outcome = Ok(0);
        // A face a blocking send waits on for its room is passed over by a droppable leg before
        // its place is taken, as the round's fan-out passes it (`BehindWaiters`): the room the
        // wait is for is not given to the droppable send that happens to look first.
        #[cfg(wz_behind_waiters)]
        let mut behind = BehindWaiters::new(droppable, self.wait_before_drop_us);
        for (at, face) in self.direct.walked_at() {
            if !face.up_since(take) || again.is_some_and(|again| !again.contains(at)) {
                continue;
            }
            #[cfg(wz_behind_waiters)]
            if behind.drops(&self.rooms, self.held_drop, at) {
                continue;
            }
            #[cfg(test)]
            self.takes.place_tries.fetch_add(1, Ordering::Relaxed);
            // A place another thread holds is held only where there are other threads.
            let sent = if droppable && <CoopForm as ThreadForm>::OTHER_THREADS {
                self.try_leg(face, at, take, leg)
            } else {
                Self::wait_leg(face, at, take, leg)
            };
            if let Some(Err(error)) = sent {
                outcome = Err(error);
            }
        }
        #[cfg(wz_behind_waiters)]
        if let Some(told) = behind.dropped() {
            self.count_unsent_drop();
            if told && outcome.is_ok() {
                outcome = Err(FanoutError::HeldConduit);
            }
        }
        outcome
    }

    /// One pass of the faces' legs of a publish that states an admission retry, whose take is
    /// numbered `take` (`Self::retry_on_faces`): `offer` on each face that take found up and,
    /// after the first pass, `again` names, its send place held or tried as
    /// [`Self::on_face_legs`] holds or tries it. What each face made of the offer is noted in
    /// `passes`, and a face that had no room is put in `no_room`, the faces the next pass offers
    /// the leg to. The faces' places are numbered by the face table, a set of which lies on the
    /// stack, so two publishes never read each other's. What the last leg that failed came to,
    /// else `Ok(0)`.
    #[cfg(all(feature = "admission-retry", wz_face_places, feature = "listen"))]
    pub(super) fn offer_face_legs(
        &self,
        droppable: bool,
        take: u64,
        again: Option<&DroppedOn>,
        no_room: &mut DroppedOn,
        passes: &mut RetryPasses,
        offer: &mut impl FnMut(LinkTxOf<'_, C, L>) -> (Result<usize, FanoutError>, Option<Offered>),
    ) -> Result<usize, FanoutError> {
        let mut outcome = Ok(0);
        for (at, face) in self.direct.walked_at() {
            if !face.up_since(take) || again.is_some_and(|again| !again.contains(at)) {
                continue;
            }
            #[cfg(test)]
            self.takes.place_tries.fetch_add(1, Ordering::Relaxed);
            let mut offered = None;
            let mut leg = |tx: LinkTxOf<'_, C, L>| {
                let (sent, made) = offer(tx);
                offered = made;
                sent
            };
            // A place another thread holds is held only where there are other threads.
            let sent = if droppable && <CoopForm as ThreadForm>::OTHER_THREADS {
                self.try_leg(face, at, take, &mut leg)
            } else {
                Self::wait_leg(face, at, take, &mut leg)
            };
            if let Some(made) = offered {
                passes.note(made);
                if made == Offered::NoRoom {
                    no_room.insert(at);
                }
            }
            if let Some(Err(error)) = sent {
                outcome = Err(error);
            }
        }
        outcome
    }

    /// `leg` on `face`, the face at place `at`, under a hold of its send place, which waits for
    /// whatever holds it now. `None`, with `leg` not run, while the place holds no parts, or
    /// holds a link the take numbered `take` did not find up.
    #[cfg(wz_face_places)]
    #[inline(always)]
    fn wait_leg(
        face: &DirectFace<L, C>,
        at: usize,
        take: u64,
        leg: &mut impl FnMut(LinkTxOf<'_, C, L>) -> Result<usize, FanoutError>,
    ) -> Option<Result<usize, FanoutError>> {
        // SAFETY: as in `Self::hold_faces`: `leg` reaches the send part only as `LinkTx`, a
        // shared borrow of the hold that ends before it.
        let mut send = unsafe { face.site.hold_send() }?;
        // Read with the place held: a link given the place since the take is not the one it found.
        if !face.up_since(take) {
            return None;
        }
        Some(leg(FaceTx {
            held: Held::Alone {
                at,
                face: &face.end,
                wire: send.tx().and_then(|tx| tx.wire()),
            },
        }))
    }

    /// `leg` of a droppable publish on `face`, the face at place `at`: its send place tried, and
    /// while another holder has it, the face passed over or the place waited for as the queue
    /// profile says (`Self::behind_held_place`). A look at the face's link lends nothing of the
    /// place (`SiteFacts`), as zenoh-pico's read takes no transmit lock to look at its transport,
    /// so a place found held is a transmit lock found taken. What the leg left owed on the link
    /// is told to the place as the try lets go. `None`, with `leg` not run, while the place
    /// holds no parts, or holds a link the take numbered `take` did not find up.
    #[cfg(wz_face_places)]
    #[inline(never)]
    fn try_leg(
        &self,
        face: &DirectFace<L, C>,
        at: usize,
        take: u64,
        leg: &mut impl FnMut(LinkTxOf<'_, C, L>) -> Result<usize, FanoutError>,
    ) -> Option<Result<usize, FanoutError>> {
        loop {
            let lent = face.site.try_lend(|parts| {
                // Read with the place held, as `Self::wait_leg` reads it.
                if !face.up_since(take) {
                    return None;
                }
                let mark = face.site.facts().write_mark();
                let sent = {
                    // SAFETY: as in `Self::hold_faces`: `leg` reaches the send part only as
                    // `LinkTx`, a borrow of the lend that ends before it.
                    let wire = unsafe { parts.parts_mut() }.tx().wire();
                    leg(FaceTx {
                        held: Held::Alone {
                            at,
                            face: &face.end,
                            wire,
                        },
                    })
                };
                face.site.tell_written(mark, parts);
                Some(sent)
            });
            match lent {
                Lend::Lent(sent) => return sent,
                Lend::Empty => return None,
                Lend::Held => {}
            }
            match self.behind_held_place(at) {
                Behind::TryAgain => core::hint::spin_loop(),
                Behind::WaitForSession => return Self::wait_leg(face, at, take, leg),
                Behind::Dropped { told, .. } => return Some(self.dropped_on_face(told)),
            }
        }
    }

    /// The groups' legs of a publish `put` where each face's leg is sent apart
    /// (`Self::put_on_faces`): each group's row's send place held, as a face's leg holds its
    /// face's, and `put` sent through the send part the place holds, the session's lock not taken.
    /// A droppable put's place is tried, and one another holder has is answered on that row alone
    /// (`Self::behind_held_place`). A row whose place holds no send part yet is passed over, and
    /// so is one outside `reached`, the groups the put's reach takes it to as the take that decided
    /// it read them (`Core::groups_reached`, `None` for every group). What the last group that
    /// failed came to, else `Ok(0)`.
    #[cfg(all(
        wz_face_places,
        feature = "group",
        feature = "multicast-beside-unicast"
    ))]
    #[inline(never)]
    pub(super) fn put_on_group_rows(
        &self,
        put: GroupPut<'_>,
        droppable: bool,
        reached: Option<super::filter_scope::GroupPlaces>,
    ) -> Result<usize, FanoutError> {
        let mut outcome = Ok(0);
        for (at, row) in self.direct.group_rows() {
            if reached.is_some_and(|reached| !reached.contains(at)) {
                continue;
            }
            if let Some(Err(error)) = self.group_leg(row, at, put, droppable) {
                outcome = Err(error);
            }
        }
        outcome
    }

    /// The group's leg of a publish `put` where the session's transport is its one group
    /// (`Self::put_on_faces`): the row at the group's place, fixed at the open
    /// (`super::GROUP_PLACE`), read with no walk of the rows and no look at a row's kind, and `put`
    /// sent through the send part its place holds, as a face's leg is, the session's lock not
    /// taken (`Self::group_leg`). Nothing is sent where the row's place holds no send part yet, nor
    /// where `reached` leaves the group out. What the group's send came to, else `Ok(0)`.
    #[cfg(all(
        wz_face_places,
        feature = "group",
        not(feature = "multicast-beside-unicast")
    ))]
    #[inline(never)]
    pub(super) fn put_on_group_rows(
        &self,
        put: GroupPut<'_>,
        droppable: bool,
        reached: Option<super::filter_scope::GroupPlaces>,
    ) -> Result<usize, FanoutError> {
        let at = super::GROUP_PLACE;
        if reached.is_some_and(|reached| !reached.contains(at)) {
            return Ok(0);
        }
        let Some(row) = self.direct.get(at) else {
            return Ok(0);
        };
        self.group_leg(row, at, put, droppable).unwrap_or(Ok(0))
    }

    /// `put` on the group whose row `row` lies at place `at`, under a hold of the row's send
    /// place. A droppable put's place is tried first, and while another holder has it, the row is
    /// passed over or the place waited for as the queue profile says (`Self::behind_held_place`),
    /// as a face's leg is (`Self::try_leg`); any other put waits for whatever holds the place now.
    /// One body for both, which ends in the one hold of the place. `None`, with nothing sent, while
    /// the place holds no send part of a group.
    #[cfg(all(wz_face_places, feature = "group"))]
    #[inline(never)]
    fn group_leg(
        &self,
        row: &DirectFace<L, C>,
        at: usize,
        put: GroupPut<'_>,
        droppable: bool,
    ) -> Option<Result<usize, FanoutError>> {
        // A place another thread holds is held only where there are other threads.
        if droppable && <CoopForm as ThreadForm>::OTHER_THREADS {
            loop {
                let lent = row.site.try_lend(|parts| {
                    // SAFETY: as below: a shared borrow of the lend, which ends before it.
                    let group = unsafe { parts.parts_mut() }.tx().group()?;
                    let sent = self.group_leg_held(group, at, put);
                    self.group_sent(row, group);
                    Some(sent)
                });
                match lent {
                    Lend::Lent(sent) => return sent,
                    Lend::Empty => return None,
                    Lend::Held => {}
                }
                match self.behind_held_place(at) {
                    Behind::TryAgain => core::hint::spin_loop(),
                    Behind::WaitForSession => break,
                    Behind::Dropped { told, .. } => return Some(self.dropped_on_face(told)),
                }
            }
        }
        // SAFETY: the leg reaches the send part only as a shared borrow of the hold, which ends
        // before it, and puts nothing into the parts.
        let mut send = unsafe { row.site.hold_send() }?;
        let group = send.tx()?.group()?;
        let sent = self.group_leg_held(group, at, put);
        self.group_sent(row, group);
        Some(sent)
    }

    /// `put` sent through `group`, the send part of the group row at place `at`, whose place
    /// the caller holds, with the session's lock not taken: the place is the one reach of the
    /// group's transmit state, and the send part answers whether the group's link is open, so a
    /// group whose session ended is sent nothing (`GroupTx::publish`). Marked at the row's place
    /// while it is sent. A session that closed sends nothing.
    #[cfg(all(wz_face_places, feature = "group"))]
    fn group_leg_held(
        &self,
        group: &GroupTxOf<L, C>,
        at: usize,
        put: GroupPut<'_>,
    ) -> Result<usize, FanoutError> {
        #[cfg(test)]
        self.takes.group_places_held.fetch_add(1, Ordering::Relaxed);
        if self.closed.load(Ordering::Acquire) {
            return Ok(0);
        }
        let _sending = SendingOn::enter(&self.sending_on, Holder::Sending(mark_of_place(at)));
        group.publish(put)
    }

    /// `put` on each group's row where the faces share one send place, the session's lock,
    /// which the caller holds (`core`): each row's send place lent by a try, as each face's link
    /// is (`super::send_through`), and the publish marked at the row's place. On the one thread
    /// of the form no other holder has a row's place while this one holds the session. Nothing is
    /// sent to a group whose session ended, nor to one `reach` does not take the put to
    /// (`Core::groups_reached`). What the last group that failed came to, else `Ok(0)`.
    #[cfg(all(
        wz_one_send_place,
        feature = "group",
        feature = "multicast-beside-unicast"
    ))]
    pub(super) fn put_on_group_rows_held(
        &self,
        core: &Core<L, C>,
        put: GroupPut<'_>,
        reach: Reach<'_>,
    ) -> Result<usize, FanoutError> {
        let mut outcome = Ok(0);
        let reached = core.groups_reached(reach);
        for (at, row) in self.direct.group_rows() {
            if let sent @ Err(_) = self.group_row_held(core, row, at, put, reached) {
                outcome = sent;
            }
        }
        outcome
    }

    /// `put` on the group where the faces share one send place and the session's transport is
    /// its one group, whose lock the caller holds (`core`): the row at the group's place, fixed at
    /// the open (`super::GROUP_PLACE`), read with no walk of the rows (`Self::group_row_held`).
    /// What the group's send came to, else `Ok(0)`.
    #[cfg(all(
        wz_one_send_place,
        feature = "group",
        not(feature = "multicast-beside-unicast")
    ))]
    pub(super) fn put_on_group_rows_held(
        &self,
        core: &Core<L, C>,
        put: GroupPut<'_>,
        reach: Reach<'_>,
    ) -> Result<usize, FanoutError> {
        let at = super::GROUP_PLACE;
        let Some(row) = self.direct.get(at) else {
            return Ok(0);
        };
        self.group_row_held(core, row, at, put, core.groups_reached(reach))
    }

    /// `put` on the group whose row `row` lies at place `at`, with the session's lock held
    /// (`core`): the row's send place lent by a try, as each face's link is
    /// (`super::send_through`), and the publish marked at the row's place. Nothing is sent to a
    /// group whose session ended, nor to one `reached` leaves out (`Core::groups_reached`). What
    /// the send came to, else `Ok(0)`.
    #[cfg(all(wz_one_send_place, feature = "group"))]
    fn group_row_held(
        &self,
        core: &Core<L, C>,
        row: &DirectFace<L, C>,
        at: usize,
        put: GroupPut<'_>,
        reached: Option<super::filter_scope::GroupPlaces>,
    ) -> Result<usize, FanoutError> {
        if group_at(&core.session.faces, &core.engine.groups, at)
            .is_none_or(|joined| joined.has_ended())
            || reached.is_some_and(|reached| !reached.contains(at))
        {
            return Ok(0);
        }
        let _sending = SendingOn::enter(&self.sending_on, Holder::Sending(mark_of_place(at)));
        let lent = row.site.try_lend(|parts| {
            // SAFETY: the publish reaches the send part only as a shared borrow of the lend,
            // which ends before it, and puts nothing into the parts.
            let group = unsafe { parts.parts_mut() }.tx().group()?;
            #[cfg(test)]
            self.takes.group_places_held.fetch_add(1, Ordering::Relaxed);
            let sent = group.publish(put);
            self.group_sent(row, group);
            Some(sent)
        });
        match lent {
            Lend::Lent(Some(sent @ Err(_))) => sent,
            _ => Ok(0),
        }
    }

    /// How many times a send reached a group's send part through its row's send place
    /// (`FaceTx::tell_group`), which a test of an operation on a group counts (`tests::group`,
    /// `std`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn groups_told(&self) -> usize {
        self.groups_told.load(Ordering::Relaxed)
    }

    /// `f` on the session's state where the dial role's face is the only face: its send place
    /// held, then the session's lock, both let go of as the hold drops (`Self::hold_dial`), and
    /// `f` run in the caller's own body, so an operation costs what it would with the session's
    /// lock alone, and the hold's one call. `None` once the session is closed.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    #[inline(always)]
    pub(super) fn live_on_link<U>(
        &self,
        f: impl FnOnce(&mut Core<L, C>, LinkTxOf<'_, C, L>) -> U,
    ) -> Option<U> {
        // Matched where `Self::hold_dial` wrote it, not moved out of its `Option`: each
        // operation's body would otherwise copy the whole hold into a frame of its own.
        let mut held = self.hold_dial();
        let (core, tx) = held.as_mut()?.parts();
        Some(f(core, tx))
    }

    /// The dial role's send place, held by a hold that waits for another send that holds it
    /// now, then the session's lock: what an operation holds where that face is the only face.
    /// A place that holds no link is not held. `None` once the session is closed, the place let
    /// go of first.
    // Out of line: every operation but a publish holds the face through this one body.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    #[inline(never)]
    fn hold_dial(&self) -> Option<DialHeld<'_, L, C>> {
        // SAFETY: an operation reaches the link's send part only as `LinkTx`, a shared borrow of
        // the hold that ends before it (`DialHeld::parts`), and what it sends is made of the
        // session's state: no handle on a cell of the link leaves the parts and none comes into
        // them.
        let mut send = unsafe { self.direct.dial().site.hold_send() };
        // Found here, once, so an operation's body reads the wire and walks no hold.
        let wire = send
            .as_mut()
            .and_then(|send| send.tx())
            .and_then(|tx| tx.wire())
            .map(NonNull::from);
        let core = self.live()?;
        Some(DialHeld {
            core: ManuallyDrop::new(core),
            send: ManuallyDrop::new(send),
            wire,
        })
    }

    /// A publish's leg where the dial role's face is the only face: `leg` under a hold of its
    /// send place, unless the place holds no link. What the leg came to when it failed, else
    /// `Ok(0)`, as a leg's own faces answer. A droppable publish that finds the place held and is
    /// dropped there, before anything of the session is taken, is what `dropped` answers, handed
    /// whether its caller is told.
    // Inlined whole: a publish's path is the one a message takes each time.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    #[inline(always)]
    pub(super) fn on_faces(
        &self,
        droppable: bool,
        mut leg: impl FnMut(LinkTxOf<'_, C, L>) -> Result<usize, FanoutError>,
        dropped: impl FnOnce(bool) -> Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        let face = self.direct.dial();
        // A place another thread holds is held only where there are other threads.
        if droppable && <CoopForm as ThreadForm>::OTHER_THREADS {
            loop {
                let lent = face.site.try_lend(|parts| {
                    let mark = face.site.facts().write_mark();
                    let sent = {
                        // SAFETY: as in `Self::hold_dial`: `leg` reaches the send part only as
                        // `LinkTx`, a borrow of the lend that ends before it.
                        let wire = unsafe { parts.parts_mut() }.tx().wire();
                        leg(FaceTx { wire })
                    };
                    face.site.tell_written(mark, parts);
                    sent
                });
                match lent {
                    Lend::Lent(sent) => return sent.map(|_| 0),
                    Lend::Empty => return Ok(0),
                    Lend::Held => {}
                }
                // A look at the link lends nothing of the place, as `Self::try_leg` reads it: a
                // place found held is a transmit lock found taken. The dial role's face is at the
                // first place.
                match self.behind_held_place(0) {
                    Behind::TryAgain => core::hint::spin_loop(),
                    Behind::WaitForSession => break,
                    // Dropped before anything of the session was taken: the caller answers it, as
                    // it answers a put dropped behind the session.
                    Behind::Dropped { told, .. } => return dropped(told),
                }
            }
        }
        // SAFETY: as in `Self::hold_dial`: `leg` reaches the send part only as `LinkTx`.
        let mut send = unsafe { face.site.hold_send() };
        // Matched where it lies, as an operation's hold is (`Self::live_on_link`): the send is
        // not moved out of its `Option` on a publish's path.
        let Some(send) = send.as_mut() else {
            return Ok(0);
        };
        let wire = send.tx().and_then(|tx| tx.wire());
        leg(FaceTx { wire })?;
        Ok(0)
    }

    /// `f` on the session's state where the faces share one send place, the session's lock: `f`
    /// runs in the caller's own body under that lock alone, as zenoh-pico's operations run under
    /// its one transmit lock, and each send of `f` lends its face's link by a try of the face's
    /// place (`super::send_through`). On the one thread of the form no other holder has a face's
    /// place while this one holds the session: a send never waits behind a read's step, which
    /// holds no face's place, and a callback, which the read hands out with the session free,
    /// runs no operation inside another. A face with no link is passed over by its try, as no
    /// send is owed a face with no link. `None` once the session is closed.
    #[cfg(wz_one_send_place)]
    #[inline(always)]
    pub(super) fn live_on_link<U>(
        &self,
        f: impl FnOnce(&mut Core<L, C>, LinkTxOf<'_, C, L>) -> U,
    ) -> Option<U> {
        let mut guard = self.live()?;
        Some(f(
            &mut guard.0,
            FaceTx {
                every: PhantomData,
                #[cfg(feature = "group")]
                groups: self,
            },
        ))
    }

    /// A publish's one leg where the faces share one send place: `leg` takes the session's lock
    /// its own way and reaches every face that is up and every group the session joined
    /// (`FaceTx::reaches`), each face's link lent by a try of its place, as zenoh-pico's put
    /// writes every peer's socket under its one transmit lock
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_mutex_lock(`). What the
    /// leg came to. A droppable publish is never held behind another send: on the one thread of
    /// the form nothing else holds the session or a face's place while it is called, so nothing is
    /// dropped at a place and `_dropped` is never asked.
    // Inlined whole: a publish's path is the one a message takes each time.
    #[cfg(wz_one_send_place)]
    #[inline(always)]
    pub(super) fn on_faces(
        &self,
        _droppable: bool,
        leg: impl FnOnce(LinkTxOf<'_, C, L>) -> Result<usize, FanoutError>,
        _dropped: impl FnOnce(bool) -> Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        leg(FaceTx {
            every: PhantomData,
            #[cfg(feature = "group")]
            groups: self,
        })
    }

    /// What a droppable publish does on the face at place `at`, whose send place another send
    /// holds now, by the queue profile's `held_drop`, with nothing of the session held
    /// (`LinkRooms::for_held_place`): pico's drops it on the face at once and tells the caller, as
    /// pico's put fails when its try of the transmit lock finds it held; zenoh's asks the face's
    /// link for room within `wait_before_drop`, tries the place again once the link took room and
    /// drops the publish on the face, untold, when it took none. A face that names no wait for its
    /// room is waited for. A build without the held-conduit wait (`tx-held-wait`) answers either
    /// profile as pico's. Where the faces share one send place no publish finds a face's held.
    #[cfg(not(wz_one_send_place))]
    fn behind_held_place(&self, at: usize) -> Behind<DroppedOn> {
        self.rooms
            .for_held_place(self.held_drop, at, self.wait_before_drop_us)
            .behind()
    }

    /// What a droppable publish's leg answers once it is dropped on a face whose send place
    /// another holder has, counted as the transport's drop as a drop behind the session is: a leg
    /// the one take of the session decided, its filter asked there. The dial role's face alone is
    /// tried before the session is taken, so its drop is answered by its caller (`Self::on_faces`).
    #[cfg(wz_face_places)]
    fn dropped_on_face(&self, told: bool) -> Result<usize, FanoutError> {
        #[cfg(feature = "transport-stats")]
        self.unsent_drops.fetch_add(1, Ordering::Relaxed);
        if told {
            Err(FanoutError::HeldConduit)
        } else {
            Ok(0)
        }
    }

    /// When the earliest face is next due, as a read's wait reads it and as the rows' read halves
    /// hold it.
    #[cfg(all(test, feature = "std", any(feature = "listen", feature = "group")))]
    pub(crate) fn faces_due_waited_and_held(&self) -> (u64, u64) {
        let held = self
            .direct
            .iter()
            .map(|face| face.read.due.earliest_us())
            .min()
            .unwrap_or(u64::MAX);
        (self.faces_due_us(), held)
    }

    /// When the one face is next due, as a read's wait under its slot hands it the session, and
    /// as its row's read half holds it.
    #[cfg(all(test, feature = "std", not(any(feature = "listen", feature = "group"))))]
    pub(crate) fn faces_due_waited_and_held(&self) -> (u64, u64) {
        let face = self.direct.dial();
        let _held = face
            .try_slot()
            .expect("no read holds the one face's slot between reads");
        (self.wait_due(face), face.read.due.earliest_us())
    }

    /// The rows of the session's face table, and the faces of them a read turns: the dial
    /// role's and each past it whose row holds a face (`Self::turned`).
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn direct_faces(&self) -> (usize, usize) {
        (self.direct.len(), self.turned().count())
    }

    /// Whether each row of the session's face table rests (`ReadHalf::marks`), the dial role's
    /// first: a row not made yet, where the tables take their memory on use, rests as a row past
    /// the dial role's does from its making.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn rows_at_rest(&self) -> Vec<bool> {
        self.direct
            .slots()
            .map(|face| face.is_none_or(|face| face.read.marks.rests()))
            .collect()
    }

    /// The rows of the session's face table marked the groups' (`PumpRows::group_rows`), and
    /// the places of the session's groups in its face table, each in order.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn group_rows_marked(&self) -> (Vec<usize>, Vec<usize>) {
        let rows = self.direct.group_rows().map(|(at, _)| at).collect();
        let places = self
            .live()
            .map(|held| held.0.engine.groups.joins().map(GroupFace::at).collect())
            .unwrap_or_default();
        (rows, places)
    }

    /// The due of the first group's row as a read's wait reads it (`Self::faces_due_us`), and when
    /// that group is to be joined again while it waits to be, each on the session's clock in
    /// microseconds. `None` with no group's row.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn group_row_and_rejoin_due_us(&self) -> Option<(u64, Option<u64>)> {
        let (at, face) = self.direct.group_rows().next()?;
        let row = face.wait_due_us(self.epoch_us);
        let rejoin = self.live().and_then(|held| {
            super::group_at(&held.0.session.faces, &held.0.engine.groups, at)?.rejoin_at_us()
        });
        Some((row, rejoin))
    }

    /// The rows of the read slots' table whose slot holds a group's session, and the places of the
    /// session's groups in its face table, each in order.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        not(feature = "threads")
    ))]
    pub(crate) fn group_rows_and_places(&self) -> (Vec<usize>, Vec<usize>) {
        let rows = self
            .direct
            .slots()
            .enumerate()
            .filter_map(|(at, face)| {
                let held = face?.try_slot()?;
                let in_row = held.0.rx().group.is_some();
                in_row.then_some(at)
            })
            .collect();
        let places = self
            .live()
            .map(|held| held.0.engine.groups.joins().map(GroupFace::at).collect())
            .unwrap_or_default();
        (rows, places)
    }

    /// Whether the dial role's face lies in the engine's own place, the faces' table inline there,
    /// rather than in a row lent from the session's arena or made in an allocation of its own.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn dial_row_lies_in_the_engine(&self) -> bool {
        let engine = core::ptr::from_ref(self) as usize;
        let dial = core::ptr::from_ref(self.direct.dial()) as usize;
        (engine..engine.saturating_add(core::mem::size_of::<Self>())).contains(&dial)
    }

    /// The rows a read walks (`PumpRows::walked`): the dial role's, and each past it up to the
    /// last that holds a face.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn walked_rows(&self) -> usize {
        self.direct.walked().count()
    }

    /// The read task's read ([`Self::read_on_task`]) made on the caller's thread: how a test of
    /// the simulated world, which runs no thread of its own, reads a session as its read task
    /// reads it, its steps with no look among it.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn read_as_task(&self) -> Result<(), SessionClosed> {
        let mut seat = self
            .seat
            .sit(&self.core)
            .expect("the test's thread is the session's one reader");
        self.read_on_task(&mut seat)
    }

    /// The due word of each row whose link is established.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn established_due_words(&self) -> Vec<u64> {
        // A cell word is read under the session's lock (`RowWord`).
        let _core = self.core.lock();
        let words = self
            .direct
            .walked()
            .filter(|face| face.site.facts().read().established)
            .map(|face| wz_session_core::due_word::wait_due_ms(&face.due_word.0))
            .collect();
        words
    }

    /// How many records the face table holds, and whether each lies in its own place of the
    /// session's face table (`FacePlace::record`), the one home of a face's record.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn records_in_rows(&self) -> (usize, bool) {
        let core = self.core.lock();
        let mut records = 0;
        let faces = &core.0.session.faces;
        let all = faces.placed_faces().all(|(at, record)| {
            records += 1;
            faces.get(at).is_some_and(|place| {
                let start = core::ptr::from_ref(place) as usize;
                let addr = core::ptr::from_ref(record) as usize;
                addr >= start && addr < start + core::mem::size_of_val(place)
            })
        });
        (records, all)
    }

    /// The due word of every row the reads walk, as a wait reads it.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn row_due_words(&self) -> Vec<u64> {
        // A cell word is read under the session's lock (`RowWord`).
        let _core = self.core.lock();
        self.direct
            .walked()
            .map(|face| wz_session_core::due_word::wait_due_ms(&face.due_word.0))
            .collect()
    }

    /// How many faces their last look found quiet (`ReadHalf::marks`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn quiet_faces(&self) -> usize {
        self.direct
            .walked()
            .filter(|face| face.read.marks.quiet_until_us().is_some())
            .count()
    }

    /// How many legs a publish's walk of the faces hands out, and how many faces that are up
    /// those legs reach between them: where each face's leg is sent apart, the walk of the faces a
    /// take found up (`Self::mark_faces_up`, `Self::on_face_legs`); elsewhere the walk
    /// `Self::on_faces` makes.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn legs_of_a_publish(&self) -> (usize, usize) {
        // Counted in cells, which the leg's closure shares with the caller.
        let (legs, reached) = (core::cell::Cell::new(0), core::cell::Cell::new(0));
        let leg = |tx: LinkTxOf<'_, C, L>| -> Result<usize, FanoutError> {
            legs.set(legs.get() + 1);
            if let Some(core) = self.live() {
                let up = core
                    .0
                    .up_wires_at()
                    .filter(|(_, wire)| {
                        // A leg of its own reaches the face whose place it holds alone.
                        #[cfg(wz_face_places)]
                        {
                            tx.held_wire(wire).is_some()
                        }
                        #[cfg(not(wz_face_places))]
                        {
                            tx.reaches(wire)
                        }
                    })
                    .count();
                reached.set(reached.get() + up);
            }
            Ok(0)
        };
        #[cfg(wz_face_places)]
        {
            let take = self
                .live()
                .map_or(u64::MAX, |core| self.mark_faces_up(&core.0, Reach::every()));
            let _ = self.on_face_legs(false, take, None, &mut { leg });
        }
        #[cfg(not(wz_face_places))]
        let _ = self.on_faces(false, leg, |_| Ok(0));
        (legs.get(), reached.get())
    }

    /// Whether the one link's send place is free now: a try of it finds no holder.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn send_place_is_free(&self) -> bool {
        !matches!(self.direct.dial().site.try_lend(|_| ()), Lend::Held)
    }

    /// Run `held` while this thread holds the send place of the dial role's face, as a send holds
    /// it: what a test of a publish that finds that place held runs beside one. `None`, with
    /// `held` not run, while the place holds no link. Compiled where its test runs: a debug
    /// build on `std`'s locks, which keeps the bar `held` runs under.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        debug_assertions,
        not(any(feature = "listen", feature = "group"))
    ))]
    pub(crate) fn holding_the_dial_send_place<U>(&self, held: impl FnOnce() -> U) -> Option<U> {
        // SAFETY: the hold lends nothing of the link: no handle on a cell of it is made.
        let send = unsafe { self.direct.dial().site.hold_send() }?;
        // A wait on the place this thread holds would never end: `held` runs barred from a wait
        // on a face, so such a wait fails at once (`FacePlace::lend`).
        let answer = {
            let _bar = wz_runtime_coop::sync::NoFaceWait::enter();
            held()
        };
        drop(send);
        Some(answer)
    }

    /// Run `held` while this thread holds the send place of the face at row `at` of the face
    /// table, as a send holds it: what a test of a publish that finds one face's place held runs
    /// beside one. `None`, with `held` not run, past the table or while the place holds no link.
    /// Compiled where its test runs (`tests::listen`): a debug build on `std`'s locks, which keeps
    /// the bar `held` runs under.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        debug_assertions,
        wz_face_places
    ))]
    pub(crate) fn holding_the_send_place_of<U>(
        &self,
        at: usize,
        held: impl FnOnce() -> U,
    ) -> Option<U> {
        let face = self.direct.get(at)?;
        // SAFETY: the hold lends nothing of the link: no handle on a cell of it is made.
        let send = unsafe { face.site.hold_send() }?;
        // A wait on the place this thread holds would never end: `held` runs barred from a wait
        // on a face, so such a wait fails at once (`FacePlace::lend`).
        let answer = {
            let _bar = wz_runtime_coop::sync::NoFaceWait::enter();
            held()
        };
        drop(send);
        Some(answer)
    }

    /// Run `held` while this thread holds the send place of the first group's row, as a send to the
    /// group holds it: what a test of a reply a group's read makes while another holder has the
    /// place runs beside one. `None`, with `held` not run, while the session joined no group or
    /// the row's place holds no group's send part yet. `held` runs with no bar on a wait for a
    /// face's place, unlike `Self::holding_the_send_place_of`'s: it may ask another engine,
    /// whose places this thread then takes as any caller's does.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        feature = "group",
        feature = "app-transport"
    ))]
    pub(crate) fn holding_the_group_place<U>(&self, held: impl FnOnce() -> U) -> Option<U> {
        let (_, row) = self.direct.group_rows().next()?;
        // SAFETY: the hold lends nothing of the group's send part: no handle on a cell is made.
        let send = unsafe { row.site.hold_send() }?;
        let answer = held();
        drop(send);
        Some(answer)
    }

    /// How many replies the groups' sessions queued while their rows' send places were held, read
    /// under the session's lock: what a test of a reply made while another holder has a group's
    /// place waits for before it reads what went out.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        feature = "group",
        feature = "app-transport",
        feature = "query",
        feature = "queryable"
    ))]
    pub(crate) fn group_replies_queued(&self) -> usize {
        self.live().map_or(0, |held| {
            held.0
                .engine
                .groups
                .joins()
                .map(GroupFace::replies_queued)
                .sum()
        })
    }

    /// How many wait on the session's plans now: writers whose faces are not at their turn, and
    /// operations that found no slot free (`plan::PlanRoom::wait_moved`).
    #[cfg(all(
        test,
        feature = "std",
        wz_plans,
        feature = "listen",
        feature = "query",
        feature = "queryable",
        debug_assertions
    ))]
    pub(crate) fn plan_writers_waiting(&self) -> usize {
        self.plans.waiting()
    }

    /// Each leg of a plan written to a face so far, in the order written: the face's place and its
    /// ticket.
    #[cfg(all(
        test,
        feature = "std",
        wz_plans,
        feature = "listen",
        feature = "query",
        feature = "queryable",
        debug_assertions
    ))]
    pub(crate) fn legs_written(&self) -> alloc::vec::Vec<(usize, u32)> {
        let counted = self.takes.legs_counted.load(Ordering::Relaxed);
        self.takes
            .legs_written
            .iter()
            .take(counted)
            .map(|word| {
                let word = word.load(Ordering::Relaxed);
                ((word >> 32) as usize, word as u32)
            })
            .collect()
    }

    /// How many faces that are up an operation reaches through the wire its hold of their place
    /// holds, and how many by a try of their own place.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn faces_reached_by_an_operation(&self) -> (usize, usize) {
        self.live_on_link(|core, tx| {
            core.up_wires_at().fold((0, 0), |(held, tried), (_, wire)| {
                if tx.held_wire(wire).flatten().is_some() {
                    (held + 1, tried)
                } else {
                    (held, tried + 1)
                }
            })
        })
        .unwrap_or((0, 0))
    }

    /// Whether an operation runs now (`Self::live_on_link`): `false` once the session is closed.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn an_operation_runs(&self) -> bool {
        self.live_on_link(|_, _| ()).is_some()
    }

    /// How many faces' send places one operation's hold tried (`Self::hold_faces`): read by a
    /// listener test (`tests::listen`), so built where it is.
    #[cfg(all(
        test,
        feature = "std",
        not(wz_round),
        wz_face_places,
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn places_tried_by_an_operation(&self) -> usize {
        let before = self.takes.place_keeps.load(Ordering::SeqCst);
        let _ = self.live_on_link(|_, _| ());
        self.takes.place_keeps.load(Ordering::SeqCst) - before
    }

    /// Inside an operation, how many faces whose place holds a link a try of their place finds
    /// held, and how many it finds free.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn places_held_by_an_operation(&self) -> (usize, usize) {
        self.live_on_link(|_, _| {
            self.direct.iter().fold((0, 0), |(held, free), face| {
                match face.site.try_lend(|_| ()) {
                    Lend::Held => (held + 1, free),
                    Lend::Lent(()) => (held, free + 1),
                    Lend::Empty => (held, free),
                }
            })
        })
        .unwrap_or((0, 0))
    }

    /// How many faces' send places another holder has now, as a try of each finds them: none once
    /// every operation and send has let go of what it held.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        not(wz_round)
    ))]
    pub(crate) fn places_held_now(&self) -> usize {
        self.direct
            .iter()
            .filter(|face| matches!(face.site.try_lend(|_| ()), Lend::Held))
            .count()
    }

    /// Inside an operation, how many faces that are up its own hold finds kept, and how many a
    /// hold under another mark finds: the operation's every face, and none, as each face names the
    /// one hold that keeps its place.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        not(wz_round)
    ))]
    pub(crate) fn faces_found_by_an_operation_and_another_hold(&self) -> (usize, usize) {
        self.live_on_link(|core, tx| {
            let other = FacesMark::new(self);
            core.up_wires_at().fold((0, 0), |(own, others), (_, wire)| {
                (
                    own + usize::from(tx.held_wire(wire).is_some()),
                    others + usize::from(other.wire_of(wire.end()).is_some()),
                )
            })
        })
        .unwrap_or((0, 0))
    }

    /// Let go of each face's link at the close, in the reader's seat, unless a reader sits in it:
    /// that read lets the links go once it has returned from the pump (`Self::read_ends`). A place
    /// a send holds keeps its parts for the face's drop, as no read pays the closed session's
    /// places (`SiteDebt::forgo`).
    pub(super) fn let_go_link(&self) {
        let Some(_seat) = self.seat.sit(&self.core) else {
            return;
        };
        for face in self.direct.iter() {
            let mut held = face.hold_slot();
            face.let_go(&mut held.0).forgo();
        }
    }

    /// Run `f` on the session's one reassembly Router with the time now on the epoch its chains
    /// are staged on: what a test of the chains the session's read ends stages its chain in and
    /// reads them by. Uncounted as a take and as a reading of the session's clock.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn with_chain_router<T>(
        &self,
        f: impl FnOnce(&mut SessionReassembly, u64) -> T,
    ) -> T {
        let now_ms = {
            let core = self.core.lock();
            core.0
                .engine
                .session_time
                .ms_at(core.0.engine.clock.now_us())
        };
        let mut held = self.direct.dial().hold_slot();
        f(held.0.rx_mut().router_mut(), now_ms)
    }

    /// The units the link of the face at row `row` dispatched so far, by the path they took, read
    /// with the face's read slot held: `None` past the table or for a face holding no link.
    #[cfg(all(test, feature = "std", feature = "listen"))]
    pub(crate) fn face_rx_paths(
        &self,
        row: usize,
    ) -> Option<wz_session_core::unicast_rx::RxPathCounts> {
        let face = self.direct.get(row)?;
        let held = face.hold_slot();
        pump_of(&held.0).map(|pump| pump.rx_path_counts())
    }

    /// Run `f` on the reassembly Router of the face at row `row` of the face table, with the time
    /// now on the epoch its chains are staged on, as `Self::with_chain_router` does on the dial
    /// role's: uncounted as a take and as a reading of the session's clock. `None` past the table.
    #[cfg(all(test, feature = "std", feature = "listen"))]
    pub(crate) fn with_face_chain_router<T>(
        &self,
        row: usize,
        f: impl FnOnce(&mut SessionReassembly, u64) -> T,
    ) -> Option<T> {
        let face = self.direct.get(row)?;
        let now_ms = {
            let core = self.core.lock();
            core.0
                .engine
                .session_time
                .ms_at(core.0.engine.clock.now_us())
        };
        let mut held = face.hold_slot();
        Some(f(held.0.rx_mut().router_mut(), now_ms))
    }

    /// The row each face of the face table answers it lies at, in the table's order, read with
    /// nothing of the face held; `None` for a row whose face is not made yet.
    #[cfg(all(test, feature = "std", feature = "listen"))]
    pub(crate) fn face_rows(&self) -> alloc::vec::Vec<Option<usize>> {
        self.direct
            .slots()
            .map(|face| face.map(DirectFace::at))
            .collect()
    }

    /// How many faces of the face table, but the one at row `row`, find a Router lent where
    /// their pumps look for one while the face at `row` lends its own there for a step: each
    /// face's read slot taken as a read takes it, uncounted. `None` past the table.
    #[cfg(all(test, feature = "std", feature = "listen"))]
    pub(crate) fn faces_lent_beside(&self, row: usize) -> Option<usize> {
        let face = self.direct.get(row)?;
        let mut held = face.hold_slot();
        // The cell borrowed shared: the handle the row's pump holds on it (`LinkRx::placing`)
        // writes it while it is lent.
        let LinkRx {
            ref mut router,
            ref lend,
            ..
        } = *held.0.rx_mut();
        Some(RouterLend::over(lend).lend_for(router, || {
            self.direct
                .iter()
                .filter(|&other| {
                    !core::ptr::eq(other, face)
                        && other
                            .try_slot()
                            .is_some_and(|other| other.0.rx().router_lent())
                })
                .count()
        }))
    }
}

#[cfg(all(test, feature = "threads", any(feature = "listen", feature = "group")))]
mod kept_wait {
    use super::{kept_wait_ms, QuietPass, ReadyRun};

    /// A quiet pass lends its turn the entries its wait found ready, written in the pump's run,
    /// rather than holding them: its value is smaller than the run, so the hand-offs between the
    /// wait and the turn copy no row of it. Turned red by a pass that carries the run by value,
    /// which the shipped library copied four times a received message (`memcpy` of the run's
    /// 136 bytes).
    #[test]
    fn a_quiet_pass_lends_the_entries_its_wait_found_ready() {
        let run = core::mem::size_of::<ReadyRun>();
        let pass = core::mem::size_of::<QuietPass<'static>>();
        assert!(
            pass < run,
            "a quiet pass takes {pass} B, the run of ready entries {run} B"
        );
    }

    /// A pass on the kept set waits until the faces' earliest instant, rounded up to a whole
    /// millisecond and at most the read's bound, and never waits at nothing for an instant that
    /// came: that pass is gathered whole.
    ///
    /// # Control
    ///
    /// An instant to come is waited for. A `kept_wait_ms` that answered `Some(0)` for an instant
    /// that came reds the second assertion; one that rounded down reds the third.
    #[test]
    fn a_pass_on_the_kept_set_never_waits_at_nothing_for_an_instant_that_came() {
        assert_eq!(kept_wait_ms(5_000, 1_000, 100), Some(4), "CONTROL: to come");
        assert_eq!(
            kept_wait_ms(1_000, 1_000, 100),
            None,
            "came: gathered whole"
        );
        assert_eq!(kept_wait_ms(1_001, 1_000, 100), Some(1), "a part rounds up");
        assert_eq!(
            kept_wait_ms(u64::MAX, 0, 100),
            Some(100),
            "the read's bound"
        );
        assert_eq!(
            kept_wait_ms(5_000, 1_000, 0),
            Some(0),
            "a read that only looks"
        );
    }
}

#[cfg(all(test, feature = "std"))]
mod parts_size_tests {
    /// The bytes the parts of one link may take in the closed form of the host's links, the
    /// nearest the tests build to the client's: what a placement writes into the face's place.
    const DIRECT_PARTS_BOUND: usize = 256;

    /// A link's parts stay within their bound, and the test names their size, which the
    /// placement's writing of them in place is measured against. Turned red by parts that grow
    /// past the bound (a wire, an actions hold or a link cell that grew).
    #[test]
    fn a_links_parts_stay_within_their_bound() {
        type Links = <crate::tests::PosixLinks as crate::ComposedLinks>::Closed;
        let bytes = core::mem::size_of::<super::DirectParts<Links, wz_runtime_posix::PosixClock>>();
        std::println!("a link's parts, closed host links: {bytes} B");
        assert!(
            bytes <= DIRECT_PARTS_BOUND,
            "a link's parts take {bytes} B, over their bound of {DIRECT_PARTS_BOUND} B"
        );
    }

    /// What a group's row's send place holds of the group, in the form kept: a handle on the
    /// transmit state laid once per group, and the declarations it names keys by. Named beside the
    /// form not kept, the transmit state and the transport's cell by value, which every row of the
    /// face table would grow by. Turned red by a send part that holds the transmit state rather
    /// than a handle on it.
    #[cfg(feature = "group")]
    #[test]
    fn a_group_rows_send_part_is_a_handle_on_its_transmit_state() {
        type Links = <crate::tests::PosixLinks as crate::ComposedLinks>::Closed;
        type Clock = wz_runtime_posix::PosixClock;
        type Sink = super::super::SinkOf<Links>;
        type Group = super::super::GroupOf<Links>;
        let handle = core::mem::size_of::<super::super::group::GroupTx<Sink, Clock, Group>>();
        let by_value = core::mem::size_of::<super::super::group::GroupCore<Sink, Clock, Group>>()
            + core::mem::size_of::<wz_session_mcu::group_drive::GroupLinkCell<Group>>();
        std::println!(
            "a group row's send part, closed host links: {handle} B as a handle, {by_value} B by value"
        );
        assert!(
            handle < by_value,
            "the handle ({handle} B) is smaller than the state it reaches ({by_value} B)"
        );
    }
}

#[cfg(all(
    test,
    feature = "std",
    not(wz_round),
    not(any(feature = "listen", feature = "group"))
))]
mod hold_tests {
    /// A hold of the dial role's place alone that holds no wire says before any send that no send
    /// through it reaches a link, so a transfer's turn stops at its first place and a change walks
    /// no face where no pace is kept (`super::super::lends_no_link`); a hold with a wire says one is
    /// lent (`tests::replay`, the CONTROL of a change made while the link is lost). Turned red by
    /// an answer that does not read the held wire.
    #[test]
    fn a_hold_of_the_dial_place_that_holds_no_wire_lends_no_link() {
        type Sink = crate::engine::SinkOf<crate::tests::PosixLinks>;
        let hold = super::FaceTx::<wz_runtime_posix::PosixClock, Sink> { wire: None };
        assert!(hold.lends_no_link(), "a place with no wire lends no link");
    }
}

#[cfg(all(test, feature = "std", wz_plans, feature = "tx-probe"))]
mod given_up_for_room {
    extern crate std;

    use core::num::NonZeroU32;
    use core::ptr::NonNull;
    use std::boxed::Box;

    use wz_session_core::session_tables::{DeclaredRow, DeclaredTable};

    use super::super::plan::{Draft, FaceLegs, LegsOf, OnFull, PlanRoom};
    use super::super::replay::{Gone, Told};
    use super::refused_for_room;

    struct NoFaces;

    impl LegsOf for NoFaces {
        fn legs_at(&self, _: usize) -> Option<&FaceLegs> {
            None
        }
    }

    fn room() -> Box<PlanRoom> {
        let mut place = Box::<PlanRoom>::new_uninit();
        // SAFETY: the box's place is aligned for a room, holds none and does not move.
        unsafe { PlanRoom::init_at(NonNull::from(&mut *place).cast(), 1) };
        // SAFETY: written whole above.
        unsafe { place.assume_init() }
    }

    fn row(at: u32) -> DeclaredRow {
        DeclaredRow {
            table: DeclaredTable::Keyexprs,
            row: NonZeroU32::new(at).expect("a row is numbered from one"),
        }
    }

    /// What the session's reader gives up of a leg its link had no room for is told as a link's
    /// refusal of its first declaration, the face's replay going back to it, and marked as one for
    /// room, so the face is not excluded for it; a leg left with nothing but retractions gives up
    /// no declaration, as a retraction is told as it is made or not at all. The plan holds the
    /// operation's own message, a declaration, a retraction and a second declaration the operation
    /// fails whole. The CONTROL is the leg given up whole, which told the face nothing. Turned red
    /// by a refusal that names a retraction or the later declaration, one not marked as for room,
    /// one that names the declaration the operation fails whole as the one refused when an
    /// earlier one is, or one made of a leg that left only a retraction.
    #[test]
    fn a_leg_given_up_for_room_goes_back_to_its_first_declaration() {
        let room = room();
        let mut slot = room
            .take(OnFull::Block(Some(0)), || 0)
            .expect("CONTROL: a free slot");
        {
            let mut draft = Draft::new(&mut slot, &NoFaces);
            assert_eq!(draft.entry(None, |_| Some(Told::Own)), Some(0));
            assert_eq!(
                draft.entry(Some(row(1)), |plan| Some(Told::Keyexpr {
                    id: 1,
                    key: plan.copy("a/b")?,
                })),
                Some(1)
            );
            assert_eq!(
                draft.entry(None, |_| Some(Told::Gone(Gone::Keyexpr(7)))),
                Some(2)
            );
            assert_eq!(
                draft.entry(Some(row(2)), |plan| Some(Told::Keyexpr {
                    id: 2,
                    key: plan.copy("c/d")?,
                })),
                Some(3)
            );
            draft.fails_whole(row(2));
        }
        let plan = slot.plan();

        let whole = refused_for_room(plan, 0b1111, 0b1111).expect("CONTROL: a declaration left");
        assert_eq!(whole.row, Some(row(1)));
        assert!(!whole.told, "CONTROL: the face was told nothing");

        let refused = refused_for_room(plan, 0b1111, 0b1110).expect("a declaration left");
        assert_eq!(refused.row, Some(row(1)), "the first declaration left");
        assert!(refused.told, "the own message was told before it");
        assert!(refused.for_room, "refused for room, not by the link");
        assert!(!refused.owes_final);
        assert!(
            refused.whole,
            "the declaration failed whole is left after it"
        );
        assert!(!refused.whole_refused, "and is not the one refused");

        let last = refused_for_room(plan, 0b1111, 0b1000).expect("the last declaration left");
        assert_eq!(last.row, Some(row(2)));
        assert!(last.whole && last.whole_refused, "the one failed whole");

        assert!(
            refused_for_room(plan, 0b1111, 0b0100).is_none(),
            "a retraction alone gives up no declaration"
        );
    }
}
