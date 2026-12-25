// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read of a session that steps each face's link session itself, the dial role's and, with
//! `listen`, each a port gave or an attach dialled, then, with `group`, each group's session,
//! and hands each record out as it is read: a build without `threads`, and with `threads` one
//! whose form gives each value a lock of its own (`build.rs`). A connection a port holds is taken
//! by the read with no face's slot held, and its face's place is taken before the session's lock
//! (`Session::accept_links`). A group's session lies in the read slot of its place's row,
//! built there by the holder of that slot from what the group's join owed the row, and stepped
//! where it lies, with other threads under the session's lock but while a record it read is
//! handed out (`Session::row_turn`).
//!
//! The link's session lies in the engine's face ([`DirectFace`]), apart from the session's state,
//! in two parts as a send and a receive use it: the receive (the pump, what its steps are handed,
//! and the Router its fragments are staged in) behind the lock the read holds while it steps the
//! pump, and the send (the link's wire) in a place of its own that every send takes, whatever its
//! thread. Each record the pump reads is dispatched under the session's lock, which is then let
//! go of, and handed out to its callback before the next record is read; a declaration that calls
//! nothing leaves the lock to the next one of the same take (`DirectSink::end_declare`). A callback
//! so finds the session free and what the records before its own did, may send on the session while
//! the link lends the frame it reads, and reads nothing when it reads the session: the face is
//! held. A send never waits for a read's step, nor for a callback inside it: the step does not hold
//! the send's place. A close from a callback ends the link's life and asks its
//! session to end; the pump goes once the read that steps it has returned from it.
//!
//! With `threads` the read task makes this read beside the program's calls, and a face's send place
//! is a lock of its own (`DirectLock`): a send on any thread waits for another send on the face,
//! never for the read. Its holder may then wait for the session's lock, so the read never waits for
//! a send: a look at a face's life, which holds that lock, changes the face's place only by a try,
//! and what the try finds held is left to the place, for its holder to carry out as it lets go. A
//! close or a let go is made by that holder (`FaceSite::empty_or_next`); a placing of a link is
//! the read's own, so the holder wakes the read for it (`FaceSite::tell_reader_or_next`, through
//! the reader the place keeps whether or not it holds parts), and the look it wakes tries the place
//! again (`Session::leave_placing`).
//!
//! Where the read takes faces past the dial role's, each face may keep a send place of its own, so
//! a send to one face waits behind no send on another (`wz_face_places`, `build.rs`: named by
//! `face-send-places`, outside the one-lock form): a publish holds each face's place alone
//! for that face's leg, and an operation holds none across faces. With `threads` it decides into
//! a plan under the session's lock and writes each face's leg under that face's place after the
//! lock (`plan`); on one thread, where no one waits behind the lock, it sends to each face under
//! the lock by a try of that face's place, one at a time. A build without it has one send place for
//! every face (`wz_one_send_place`), as zenoh-pico has one transmit lock for all its peers: an
//! operation runs under the session's lock in its caller, a publish is one leg that reaches every
//! face, and each send lends its face's link by a try of the face's place, which no other holder
//! has: the one thread holds the session, the one-lock form keeps every place under that lock, and
//! the send-lock form (`wz_send_lock`) takes the session's send lock before it, as every wait on a
//! place does.
//!
//! Where the link stands is the life of the face's row (`UnicastLink`), the session's one
//! record of it, as in a build whose links are tasks: the engine's face holds what the life's
//! effects are carried out with (the dial under way, the link it made, the pump) and nothing of
//! where the link stands.

use super::*;
use wz_capi_port::EngineCallbacks;

#[cfg(any(
    feature = "router",
    feature = "threads",
    wz_face_joins,
    wz_owes_answers,
    wz_put_marks
))]
use crate::atomic::AtomicBool;
#[cfg(wz_face_joins)]
use crate::atomic::{AtomicPtr, AtomicUsize};
use core::hint::cold_path;
use core::marker::PhantomData;
use core::mem::ManuallyDrop;
use core::mem::MaybeUninit;
#[cfg(any(feature = "listen", feature = "group"))]
use core::ops::ControlFlow;
use core::ptr::addr_of_mut;

#[cfg(any(
    wz_leaders,
    all(
        test,
        feature = "std",
        any(
            all(feature = "group", feature = "app-transport"),
            all(feature = "listen", feature = "reassembly-router")
        )
    )
))]
use crate::form::try_lock_ranked;
use crate::form::{lend_guarded, LentGuarded};
#[cfg(any(wz_leaders, test, debug_assertions))]
use crate::form::{lock_ranked, RankedGuard, StateGuard};

#[cfg(wz_plans)]
use super::plan::{self, Draft, OnFull, PlanSlot};
#[cfg(any(wz_plans, wz_owes_answers))]
use wz_session_core::session_actions::RoomAsk;
#[cfg(wz_plans)]
use wz_session_core::session_tables::DeclaredRow;

#[cfg(any(wz_runtime_resource_snapshot, feature = "link-facts"))]
use wz_runtime_coop::faces::MessageCount;
#[cfg(feature = "listen")]
use wz_runtime_coop::faces::PortsFound;
#[cfg(wz_place_waits)]
use wz_runtime_coop::faces::SitePlacing;
#[cfg(any(
    wz_transmit_hold,
    wz_face_writes,
    feature = "group",
    wz_owes_answers,
    not(any(feature = "listen", wz_send_lock))
))]
use wz_runtime_coop::faces::SiteSend;
#[cfg(wz_runtime_link_owes)]
use wz_runtime_coop::faces::WriteMark;
use wz_runtime_coop::faces::{
    FaceSite, LentLink, LinkEnd, PeerSite, PlacedLink, ReadFacts, ReadTurn, SendParts, SiteWire,
    WireParts,
};
use wz_runtime_coop::link_cells::FaceParts;
use wz_runtime_coop::pump_rows::PumpRows;
#[cfg(any(feature = "listen", feature = "group"))]
use wz_runtime_coop::pump_rows::RowMarks;
use wz_runtime_coop::session_drive::InPlace;
#[cfg(feature = "group")]
use wz_runtime_coop::session_drive::MadeHold;
#[cfg(feature = "listen")]
use wz_runtime_coop::session_drive::{LinkBody, PlacedBody};
use wz_runtime_coop::session_runtime::CoopActions;
#[cfg(not(feature = "threads"))]
use wz_runtime_coop::sync::ConfinedOwner;
use wz_runtime_coop::transport::{
    kernel_params, LinkOf, LinkRecordOf, OpenedAs, PlacedOf, PlacedWire, PumpPlace, RowLink,
};
#[cfg(feature = "liveliness")]
use wz_session_core::declare::remote::DeclKind;
use wz_session_core::driver_loop::DriverLoopOutcome;
#[cfg(wz_push_runs)]
use wz_session_core::driver_loop::RepeatSink;
use wz_session_core::driver_loop::{InPlaceRecord, LentDeclare, RecordKind};
use wz_session_core::face_read::ThroughInput;
#[cfg(any(feature = "listen", feature = "group"))]
use wz_session_core::face_read::{FaceMarks, RowKind};
use wz_session_core::face_read::{FaceRead, FaceRx, ReadInput, Walked};
use wz_session_core::link_life::{
    FaceIo, LetGoIo, LinkInput, LinkPhase, LoseIo, Refused, SessionEndedBy,
};
use wz_session_core::peer_row::{PeerCommon, PeerRow};
use wz_session_core::placed::ValuePlace;
use wz_session_core::row_link::{RowGate, RowPlace};
use wz_session_core::session_timers::RowTimers;
#[cfg(feature = "group")]
use wz_session_core::session_timers::TimerEntry;
#[cfg(any(feature = "listen", feature = "group"))]
use wz_session_core::session_timers::NEVER;
#[cfg(feature = "group")]
use wz_session_core::transport_refusal::LinkOpenError;

#[cfg(wz_leaders)]
use super::leader_seat::{LentSet, NONE_LENT};
#[cfg(feature = "interest-answer")]
use super::link_writer::LinkWriter;
#[cfg(feature = "group")]
use super::room_wait::GroupsSent;

mod row_site;

/// What a put sent under its faces' promises sends on one face under the hold of its send place,
/// lent to a walk that is one body for the asking and the sending.
#[cfg(all(wz_face_places, feature = "push", wz_promises))]
type LentLeg<'s, C, L> = dyn FnMut(LinkTxOf<'_, C, L>) -> Option<FanoutError> + 's;

/// What a walk of a publish's faces sends each face it reaches, under the hold of the face's place
/// (`Session::face_leg`): a put's pass sends its own leg (`PassLeg`), sent in the pass's frame, and
/// a leg lent under the faces' promises or a test's closure is sent as any `FnMut` is. What the
/// pass gathers over its faces (`P`, a put's the faces it found no room on) is its caller's, lent
/// to each face's send, so no leg keeps it.
#[cfg(wz_face_writes)]
pub(super) trait FaceLeg<C: ClockSource + 'static, D: ?Sized + DynSink, P: ?Sized> {
    /// Send the leg on the face whose place `tx` holds, what the pass gathers in `pass`: what its
    /// send failed with, if it did. One byte, so it comes back through the walk in a register: the
    /// publish's `Result` is made of it once, by what answers the caller.
    fn send(&mut self, tx: FaceTx<'_, C, D>, pass: &mut P) -> Option<FanoutError>;
}

#[cfg(wz_face_writes)]
impl<C, D, F> FaceLeg<C, D, ()> for F
where
    C: ClockSource + 'static,
    D: ?Sized + DynSink,
    F: FnMut(FaceTx<'_, C, D>) -> Option<FanoutError> + ?Sized,
{
    #[inline(always)]
    fn send(&mut self, tx: FaceTx<'_, C, D>, _: &mut ()) -> Option<FanoutError> {
        self(tx)
    }
}

/// What a walk of a publish's faces' legs keeps from one face to the next
/// (`Session::walk_face_legs`): whether the publish may be dropped and is judged on all of its
/// faces together (`whole`), whether the next face's place is tried rather than waited for, and the
/// last leg's failure, a small value apart from the answer, so the walk keeps no `Result` of a leg
/// to copy each face.
#[cfg(wz_face_writes)]
struct PlaceWalk {
    droppable: bool,
    whole: bool,
    tries: bool,
    failed: Option<FanoutError>,
    #[cfg(wz_behind_waiters)]
    behind: BehindWaiters,
}

/// The places a set of faces names, lowest first (`Session::set_places`): the word being taken
/// and the place its lowest bit stands for, the words left, and where a set of every face ends.
#[cfg(wz_face_writes)]
struct SetPlaces<'s> {
    words: core::slice::Iter<'s, u64>,
    word: u64,
    base: usize,
    next: usize,
    every_to: usize,
}

#[cfg(wz_face_writes)]
impl<'s> SetPlaces<'s> {
    /// The places of `words`, the set's bits, and past them every place below `every_to`, the
    /// end of a set of every face (none of a set named by its bits). The first word is taken here,
    /// so a set of one word is walked by its bits alone and ends at the first look past them.
    #[inline(always)]
    fn over(words: &'s [u64], every_to: usize) -> Self {
        let (word, rest) = match words.split_first() {
            Some((first, rest)) => (*first, rest),
            None => (places_below(every_to), &[][..]),
        };
        Self {
            words: rest.iter(),
            word,
            base: 0,
            next: u64::BITS as usize,
            every_to,
        }
    }
}

#[cfg(wz_face_writes)]
impl Iterator for SetPlaces<'_> {
    type Item = usize;

    #[inline(always)]
    fn next(&mut self) -> Option<usize> {
        loop {
            if self.word != 0 {
                let at = self.base.wrapping_add(self.word.trailing_zeros() as usize);
                self.word &= self.word.wrapping_sub(1);
                return Some(at);
            }
            self.word = match self.words.next() {
                Some(word) => *word,
                None => match self.every_to.saturating_sub(self.next) {
                    0 => return None,
                    left => places_below(left),
                },
            };
            self.base = self.next;
            self.next = self.next.wrapping_add(64);
        }
    }
}

/// The word of a set of every face whose first `left` places are rows of the walk, past the words
/// of the set: every bit where `left` is a word's width or more.
#[cfg(wz_face_writes)]
#[inline(always)]
fn places_below(left: usize) -> u64 {
    if left >= u64::BITS as usize {
        u64::MAX
    } else {
        !u64::MAX.wrapping_shl(left as u32)
    }
}

pub(super) use row_site::PlaceKey;
pub(super) use row_site::RowSite;

#[cfg(feature = "queryable")]
use wz_session_core::driver_loop::{AskPlace, AskRoom};
#[cfg(feature = "group")]
use wz_session_core::response_sink::FaceSink;
use wz_session_core::response_sink::{DeclareReplySink, LivelinessGetPrune, ResponseSink};

/// Where a reader of a session's policies and limits reads them, for a test.
#[cfg(all(
    test,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "local-queryable"
))]
pub(crate) type SettingsAt = (
    *const wz_session_core::policy::SessionPolicy,
    *const wz_session_core::limits::SessionLimits,
);

/// The record of a face's link, its session and the transport it is stepped with, which the read
/// steps itself with no loop and no runtime, reading the link as the type the stack's links are
/// (`LinkOf`): where their set is closed, with no table.
type DirectRecord<L, C, Abi> = LinkRecordOf<FaceRec<C, L, Abi>, LinkOf<FaceRec<C, L, Abi>>>;

/// How the session of the one link the read steps itself ends ([`LinkEnd`]): as the read's last
/// step of the pump said, and, asked by the session, once the read has returned from the pump.
pub(crate) struct DirectEnd {
    /// The word of the face that holds the link (`owed::OwesMark`), where its end is told.
    mark: NonNull<owed::OwesMark>,
}

impl DirectEnd {
    /// Whether this is the end of the face whose word is `mark`: each face's word lies in the
    /// face, so it names it.
    #[cfg(wz_face_places)]
    pub(super) fn is_of(&self, mark: &owed::OwesMark) -> bool {
        core::ptr::eq(self.mark(), mark)
    }

    /// The word the end reads and writes.
    fn mark(&self) -> &owed::OwesMark {
        // SAFETY: the word is a field of one of the engine's faces, each of which lies in its
        // row of the faces' table (`FaceSlots`) from the engine's making to its drop. A wire,
        // which holds this end, is reached only through the engine's state: by the engine's drop
        // before its fields go, and not after, as an end does nothing in its own drop.
        unsafe { self.mark.as_ref() }
    }
}

impl LinkEnd for DirectEnd {
    fn finished(&self) -> bool {
        self.mark().word().link_ended()
    }

    fn abort(&self) {
        self.mark().ask_end();
    }

    fn over(&self) -> bool {
        self.mark().word().link_over()
    }
}

/// What the records a read hands out of a face are read through, beside the session's tables: a
/// link's actions, which answer its one peer, or, in a build that joins groups, the one of the two
/// kinds the face is (`FaceSink`), so the dispatch of every face's records is one body and the
/// face's kind is read where an answer is written. Only a link's records answer through a sink
/// under the session's lock; a group's are answered with that lock let go of, under its row's send
/// place (`group::GroupRecords`).
pub(crate) trait RecordActions {
    /// What the dispatch of a link's records stages its replies and its answers on.
    type Sink: ResponseSink + DeclareReplySink + LivelinessGetPrune;

    /// The sink the face's records are answered through under the session's lock, for as long as
    /// `leave` keeps every other writer out of the link: `None` for a group's, which answers none
    /// there.
    #[cfg(feature = "interest-answer")]
    fn sink<'s>(&'s self, leave: &'s LinkWriter<'_>) -> Option<&'s Self::Sink>;

    /// Hold the replies the face's link sends from now on in their open frame, and say whether this
    /// call raised the hold (`SessionLinkActions::hold_replies`). Nothing is written, so the read
    /// raises it with no send place; what it held leaves by `Session::answer`, under that place,
    /// and by no method of this trait. A group's records hold none.
    #[cfg(feature = "queryable")]
    fn hold_replies(&self) -> bool;

    /// Whether the face's peer is a client the session holds south of it, which a session that
    /// asks its faces tells only what the FUTURE Interests it keeps ask for
    /// (`EngineHalf::asks_faces`), and so keeps them of.
    #[cfg(any(feature = "interest-answer", feature = "keeps-client-interests"))]
    fn holds_client_south(&self) -> bool;

    /// Note on the face's session what `record`, a Declare of its peer's, says of the end of the
    /// peer's initial declarations (`SessionLinkActions::note_peer_final_in`), which the
    /// `until-declarations-synced` values of `reliable-gap-reconnect` wait for before a jump of
    /// the reliable channel is no longer a lost link. A group's members are judged by the group's
    /// own rule, so a group's records note nothing.
    fn note_peer_final(&self, record: InPlaceRecord<'_, '_>);

    /// Whether the face's link keeps its peer's Interests in key expressions, under
    /// `south-on-interest` to a node the session stands north of
    /// (`SessionLinkActions::keeps_key_interests`). A group keeps none.
    #[cfg(feature = "keyexpr-declare-on-interest")]
    fn keeps_peer_key_interests(&self) -> bool;

    /// Keep on the face's link what `interest` says of the key expressions its peer asks for
    /// (`SessionLinkActions::note_key_interest`).
    #[cfg(feature = "keyexpr-declare-on-interest")]
    fn note_peer_key_interest(&self, interest: wz_session_core::shared_key_ids::KeyInterest<'_>);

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

    /// The face's peer as the session's ingress rules read it, `None` for a face they do not
    /// govern.
    #[cfg(feature = "interceptors")]
    fn ingress_peer(&self) -> Option<&dyn super::ingress::FacePeer>;

    /// What the face's tables read of the shared memory its peer names, as the face's link's
    /// session holds it now (`registry::ShmStamp`); `None` for a face no handshake stamps.
    #[cfg(feature = "transport-shm")]
    fn shm_stamp(&self) -> Option<super::registry::ShmStamp>;
}

/// A link's records are answered by its session's actions, to its one peer.
impl<C: ClockSource + 'static, D: ?Sized + DynSink> RecordActions for &LinkActions<C, D> {
    type Sink = LinkActions<C, D>;

    #[cfg(feature = "interest-answer")]
    #[inline(always)]
    fn sink<'s>(&'s self, _leave: &'s LinkWriter<'_>) -> Option<&'s Self::Sink> {
        Some(self)
    }

    #[cfg(feature = "queryable")]
    #[inline(always)]
    fn hold_replies(&self) -> bool {
        LinkActions::hold_replies(self)
    }

    #[cfg(any(feature = "interest-answer", feature = "keeps-client-interests"))]
    fn holds_client_south(&self) -> bool {
        LinkActions::holds_client_south(self)
    }

    #[inline(always)]
    fn note_peer_final(&self, record: InPlaceRecord<'_, '_>) {
        self.note_peer_final_in(record);
    }

    #[cfg(feature = "keyexpr-declare-on-interest")]
    fn keeps_peer_key_interests(&self) -> bool {
        self.keeps_key_interests()
    }

    #[cfg(feature = "keyexpr-declare-on-interest")]
    fn note_peer_key_interest(&self, interest: wz_session_core::shared_key_ids::KeyInterest<'_>) {
        let _ = self.note_key_interest(interest);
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

    #[cfg(feature = "interceptors")]
    fn ingress_peer(&self) -> Option<&dyn super::ingress::FacePeer> {
        Some(*self)
    }

    #[cfg(feature = "transport-shm")]
    fn shm_stamp(&self) -> Option<super::registry::ShmStamp> {
        Some(super::registry::ShmStamp {
            negotiated: self.is_shm(),
            protocols: self.shm_peer_protocols(),
            handoff: self
                .shm_take_handoff_update()
                .map(|update| update.map(alloc::sync::Arc::from)),
        })
    }
}

/// The records of a face of either kind are read as the kind the face is. A group's are read
/// beside its row (`group::GroupRecords`): its members are none of them the one peer a
/// declaration watch is told of, none names a key by the shared dictionary a reply mirrors, and
/// none negotiates anything with the session, so no handshake stamps its tables.
#[cfg(feature = "group")]
impl<A: RecordActions, K, C, G, Abi: EngineCallbacks> RecordActions
    for FaceSink<A, &super::group::SlotRef<K, C, G, Abi>>
where
    K: ?Sized + DynSink,
    C: ClockSource,
    G: wz_runtime_coop::group_transport::SplitGroup,
{
    type Sink = A::Sink;

    #[cfg(feature = "interest-answer")]
    #[inline(always)]
    fn sink<'s>(&'s self, leave: &'s LinkWriter<'_>) -> Option<&'s A::Sink> {
        match self {
            FaceSink::Link(link) => link.sink(leave),
            FaceSink::Group(_) => None,
        }
    }

    #[cfg(feature = "queryable")]
    #[inline(always)]
    fn hold_replies(&self) -> bool {
        match self {
            FaceSink::Link(link) => link.hold_replies(),
            FaceSink::Group(_) => false,
        }
    }

    #[cfg(any(feature = "interest-answer", feature = "keeps-client-interests"))]
    fn holds_client_south(&self) -> bool {
        match self {
            FaceSink::Link(link) => link.holds_client_south(),
            FaceSink::Group(_) => false,
        }
    }

    #[inline(always)]
    fn note_peer_final(&self, record: InPlaceRecord<'_, '_>) {
        if let FaceSink::Link(link) = self {
            link.note_peer_final(record);
        }
    }

    #[cfg(feature = "keyexpr-declare-on-interest")]
    fn keeps_peer_key_interests(&self) -> bool {
        match self {
            FaceSink::Link(link) => link.keeps_peer_key_interests(),
            FaceSink::Group(_) => false,
        }
    }

    #[cfg(feature = "keyexpr-declare-on-interest")]
    fn note_peer_key_interest(&self, interest: wz_session_core::shared_key_ids::KeyInterest<'_>) {
        if let FaceSink::Link(link) = self {
            link.note_peer_key_interest(interest);
        }
    }

    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    fn record_peer(&self) -> Option<wz_session_core::session_zid::SessionZid> {
        match self {
            FaceSink::Link(link) => link.record_peer(),
            FaceSink::Group(_) => None,
        }
    }

    #[cfg(all(feature = "queryable", feature = "shared-key-ids"))]
    fn keep_request_keys(&self, event: &IterationEvent<'_, '_>) {
        if let FaceSink::Link(link) = self {
            link.keep_request_keys(event);
        }
    }

    // Upstream installs no access control on a multicast transport, and neither does a session
    // that does not govern its groups; one that does judges each member as the group.
    #[cfg(feature = "interceptors")]
    fn ingress_peer(&self) -> Option<&dyn super::ingress::FacePeer> {
        match self {
            FaceSink::Link(link) => link.ingress_peer(),
            #[cfg(feature = "access-acl-multicast")]
            FaceSink::Group(group) => group
                .governed()
                .map(|peer| peer as &dyn super::ingress::FacePeer),
            #[cfg(not(feature = "access-acl-multicast"))]
            FaceSink::Group(_) => None,
        }
    }

    #[cfg(feature = "transport-shm")]
    fn shm_stamp(&self) -> Option<super::registry::ShmStamp> {
        match self {
            FaceSink::Link(link) => link.shm_stamp(),
            FaceSink::Group(_) => None,
        }
    }
}

/// What a read answers the records of a face through: a link's actions in a build that joins no
/// group, and either kind of face's in one that does, one type for both, so the read's sink and
/// every dispatch under it are one body.
#[cfg(not(feature = "group"))]
type FaceAnswer<'a, L, C> = &'a LinkActions<C, SinkOf<L>>;
#[cfg(feature = "group")]
type FaceAnswer<'a, L, C, Abi> = FaceSink<
    &'a LinkActions<C, SinkOf<L>>,
    &'a super::group::SlotRef<SinkOf<L>, C, GroupOf<L>, Abi>,
>;

/// A face's records as the read lends them, of its one answer type: what every walk of a record
/// reads them as, so each walk is one body for every kind of face.
#[cfg(not(feature = "group"))]
pub(super) type ReadRecords<'a, L, C, Abi> = RecordsLent<'a, FaceAnswer<'a, L, C>, Abi>;
#[cfg(feature = "group")]
pub(super) type ReadRecords<'a, L, C, Abi> = RecordsLent<'a, FaceAnswer<'a, L, C, Abi>, Abi>;

/// What the read hands each step of a face's pump with, beside the engine: the face the pump
/// serves, what its records are read through (a link's actions, a group's row), and the
/// session's planes the dispatch of a record writes.
pub(crate) struct FaceRecords<A, Abi: EngineCallbacks> {
    pub(super) face: HeldFace,
    pub(super) actions: A,
    /// The callbacks of the engine whose query plane the records are dispatched to.
    pub(super) abi: core::marker::PhantomData<fn() -> Abi>,
    #[cfg(feature = "queryable")]
    pub(super) plane: PlacedRef<QueryPlane<Abi>>,
    /// Whether a run of Pushes was dispatched that no later record of the frame ended yet: what a
    /// test counts the runs a frame's own record ends by (`DirectSink::end_push_run`).
    #[cfg(all(test, feature = "std", feature = "queryable"))]
    pub(super) after_pushes: bool,
    /// The Push the read keeps, by whose bytes it knows the link's (`repeats`).
    #[cfg(wz_push_runs)]
    pub(super) repeats: super::push::repeats::PushRepeats<Abi>,
    /// What the read owes its peer's Interests: the rest of the answer the link had no room for,
    /// which the read goes on with before it reads another record (`DirectSink::resume_answer`),
    /// and whether the Interests read after it fill the rows they are kept owed in: its link's
    /// own, made anew with it.
    #[cfg(feature = "interest-answer")]
    pub(super) owed_answer: super::replay::OwedAnswers,
}

impl<A, Abi: EngineCallbacks> FaceRecords<A, Abi> {
    /// The records of `face`, read through `actions`: a new link's or a new join's, so nothing of
    /// its peer's naming is kept yet, nor any answer owed it.
    #[inline(always)]
    pub(super) fn new(
        face: HeldFace,
        actions: A,
        #[cfg(feature = "queryable")] plane: PlacedRef<QueryPlane<Abi>>,
    ) -> Self {
        Self {
            face,
            actions,
            abi: core::marker::PhantomData,
            #[cfg(feature = "queryable")]
            plane,
            #[cfg(all(test, feature = "std", feature = "queryable"))]
            after_pushes: false,
            #[cfg(wz_push_runs)]
            repeats: super::push::repeats::PushRepeats::new(),
            #[cfg(feature = "interest-answer")]
            owed_answer: Default::default(),
        }
    }
}

/// Whether a record of `kind` leaves standing what a link's read keeps of the Pushes before it
/// (`repeats`): a Push writes nothing of the peer's naming, and every
/// other kind may. Every kind is named, so a kind added is placed here before it compiles.
#[cfg(wz_push_runs)]
const fn keeps_pushes_known(kind: RecordKind) -> bool {
    match kind {
        RecordKind::Push => true,
        RecordKind::Request
        | RecordKind::Response
        | RecordKind::ResponseFinal
        | RecordKind::Declare
        | RecordKind::Interest
        | RecordKind::Oam => false,
    }
}

/// The records of a link, answered by its session's actions.
pub(super) type LinkRecords<C, D, Abi> = FaceRecords<LinkHandle<C, D>, Abi>;

// Written for the handle's own type rather than `LinkRecords<C, D>`, as `RecordActions`'s impl for a
// link's actions is: the alias's handle is a projection, out of which an impl's header cannot
// read `C`.
impl<C: ClockSource + 'static, D: ?Sized + DynSink, Abi: EngineCallbacks>
    FaceRecords<CoopActions<LinkActions<C, D>>, Abi>
{
    /// What the link whose records these are says of its peer once its handshake completed
    /// (`UpFacts`), read off the records' own handle on the link's actions, its queries answered
    /// under `generation`, and what it says of itself written in `apart`.
    #[inline(always)]
    fn up_facts(
        &self,
        #[cfg(feature = "queryable")] generation: u64,
        apart: SaidApart<'_>,
    ) -> UpFacts {
        UpFacts::of_actions(
            &*self.actions,
            #[cfg(feature = "queryable")]
            generation,
            apart,
        )
    }
}

impl<A, Abi: EngineCallbacks> FaceRecords<A, Abi> {
    /// The records as a step of the face's read lends them to its sink, answered through what
    /// `answer` reads the face's actions as: the read's one answer type, whatever the face's kind,
    /// the queries it reads answered under `generation`, the face's link's or its group's join's.
    fn lend<'a, X>(
        &'a mut self,
        #[cfg(feature = "queryable")] generation: u64,
        answer: impl FnOnce(&'a A) -> X,
    ) -> RecordsLent<'a, X, Abi> {
        let Self {
            face,
            actions,
            abi: _,
            #[cfg(feature = "queryable")]
            plane,
            #[cfg(all(test, feature = "std", feature = "queryable"))]
            after_pushes,
            #[cfg(wz_push_runs)]
            repeats,
            #[cfg(feature = "interest-answer")]
            owed_answer,
        } = self;
        RecordsLent {
            face: *face,
            answer: answer(actions),
            #[cfg(feature = "queryable")]
            plane,
            #[cfg(feature = "queryable")]
            generation,
            #[cfg(all(test, feature = "std", feature = "queryable"))]
            after_pushes,
            #[cfg(wz_push_runs)]
            repeats,
            #[cfg(feature = "queryable")]
            refused: core::cell::Cell::new(None),
            #[cfg(wz_owes_answers)]
            left_unsent: core::cell::Cell::new(false),
            #[cfg(feature = "interest-answer")]
            owed_answer,
            lent: core::marker::PhantomData,
        }
    }
}

/// A face's records as a step of its read lends them to the read's sink: the face, what its
/// records are answered through (`X`, the read's one answer type), the planes the dispatch of a
/// record writes, and, for the tests, the mark of the run of Pushes it is in, which outlives the
/// step.
pub(super) struct RecordsLent<'a, X, Abi: EngineCallbacks> {
    pub(super) face: HeldFace,
    pub(super) answer: X,
    #[cfg(feature = "queryable")]
    pub(super) plane: &'a PlacedRef<QueryPlane<Abi>>,
    /// The face's generation, which the queries it carries are answered under.
    #[cfg(feature = "queryable")]
    pub(super) generation: u64,
    /// Whether a run of Pushes was dispatched that no later record of the frame ended yet.
    #[cfg(all(test, feature = "std", feature = "queryable"))]
    after_pushes: &'a mut bool,
    /// The Push the read keeps, by whose bytes it knows the link's.
    #[cfg(wz_push_runs)]
    repeats: &'a mut super::push::repeats::PushRepeats<Abi>,
    /// The Final of the Request the step refused for want of a row, on the reader's own stack
    /// until the session's lock is let go of and the face's mark keeps it
    /// (`DirectSink::keep_refused`), as the face's answers are sent after that lock.
    #[cfg(feature = "queryable")]
    pub(super) refused: core::cell::Cell<Option<wz_session_core::query_plane::UnsentFinal>>,
    /// Whether the step left a Final in its query's row, for the face to be marked as owed once
    /// the session's lock is let go of (`DirectSink::mark_left_unsent`).
    #[cfg(wz_owes_answers)]
    pub(super) left_unsent: core::cell::Cell<bool>,
    /// What the read owes its peer's Interests (`FaceRecords::owed_answer`).
    #[cfg(feature = "interest-answer")]
    owed_answer: &'a mut super::replay::OwedAnswers,
    /// The step's lend of the face's records and the read's answer type, which a build that
    /// answers no record and lends no query plane holds nothing else of.
    lent: core::marker::PhantomData<RecordsLend<'a, X, Abi>>,
}

/// What `RecordsLent` holds of its lend where no field holds it: the step's borrow of the face's
/// records, the read's answer type, and the engine's callbacks.
type RecordsLend<'a, X, Abi> = (&'a mut (), X, fn() -> Abi);

/// The read slot of a face's row, held under its rank where reads lead and follow each other
/// (`leader_seat`): what such a read keeps of the faces it claimed once it stood up.
#[cfg(any(wz_leaders, test, debug_assertions))]
type HeldSlot<'a, L, C, Abi> = RankedGuard<StateGuard<'a, Confined<RowRead<L, C, Abi>>>>;
/// The read slot of a face's row, reached in the reader's seat.
#[cfg(not(any(wz_leaders, test, debug_assertions)))]
type HeldSlot<'a, L, C, Abi> = SeatSlot<'a, L, C, Abi>;

/// The read slot of a face's row as the one reader of a session reaches it, in the reader's seat,
/// with no take of its own (`Session::seat_slot`).
type SeatSlot<'a, L, C, Abi> = LentGuarded<'a, Confined<RowRead<L, C, Abi>>>;

impl<X: RecordActions, Abi: EngineCallbacks> RecordsLent<'_, X, Abi> {
    /// Dispatch `event`, an event of the face that is no record (a verdict of the link, an empty
    /// frame), to the face's tables `hand` reaches, the held session's.
    fn dispatch<Rec: registry::RowParts, Eng, Held>(
        &self,
        hand: &mut Dispatch<'_, Rec, Abi, Eng, Held>,
        event: IterationEvent<'_, '_>,
    ) {
        let face = self.face;
        // A message of the link's handshake may have moved what its session negotiated of shared
        // memory, and the records that follow it in the link are read by what it left.
        #[cfg(feature = "transport-shm")]
        if matches!(event, IterationEvent::Poll(DriverLoopOutcome::AdvancedFsm)) {
            if let Some(stamp) = self.answer.shm_stamp() {
                hand.stamp_shm(face, stamp);
            }
        }
        // What the link's receive told its readers of the build's key table is the face's tables'
        // to read the peer's ids by from the next record on (`FaceRow::follow_link`). A group's
        // receive tells none: it negotiates nothing with its members.
        #[cfg(feature = "static-key-ids")]
        if matches!(event, IterationEvent::KeyTable(_)) {
            hand.follow_link(face, event);
        }
        // What the declaration watches are told of this frame is this face's peer's.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        hand.hear_decl_link(|| self.answer.record_peer());
        hand.dispatch_event(face, event);
    }

    /// Dispatch a record that is not a Push, lent where its frame lies, by `entry`, the entry of
    /// its kind the one dispatch matched it to, into the face's tables `hand` reaches, the held
    /// session's.
    #[inline(always)]
    fn dispatch_record_by<'d, Rec: registry::RowParts, Eng, Held>(
        &self,
        hand: &mut Dispatch<'d, Rec, Abi, Eng, Held>,
        entry: impl FnOnce(&mut Dispatch<'d, Rec, Abi, Eng, Held>, HeldFace),
    ) {
        let face = self.face;
        // What the declaration watches are told of this record is this face's peer's.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        hand.hear_decl_link(|| self.answer.record_peer());
        entry(hand, face);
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
}

/// The walk of the query `rid` of a face of `generation` at place `at` owes its Final, of `qos`
/// (`RecordsLent::owe_query_final`): one due now is left in its row, its face told so, to be sent once
/// the session's lock is let go of (`Session::send_answers_owed`). One its query holds no row for
/// is left in `left`, as the Final of a Request refused for want of a row is, for the face's mark
/// to keep once that lock is let go of (`DirectSink::keep_refused`): a send under the lock may
/// wait neither for a link's room nor for a group row's send place. None comes here: the
/// walk owes the Final only of a query its pin took a row for (`Arrival::answering`), and that
/// row, still arriving, is taken out by nothing before the Final it owes (`FinalHolds::settle`).
/// Where every send ends in its call every Final due is left in `left`, its row let go of, and sent
/// once that lock is let go of (`Session::send_final`).
/// Whether a Final was left in its row, which the caller marks its face as owed
/// (`RecordsLent::left_unsent`).
/// Out of line and of no kind of face: every face's records owe their Finals by this body.
#[cfg(feature = "queryable")]
#[inline(never)]
pub(super) fn keep_final<Abi: EngineCallbacks>(
    plane: &QueryPlane<Abi>,
    generation: u64,
    at: usize,
    rid: wz_session_core::wire_id::RequestId,
    qos: wz_session_core::sample::QosLevel,
    left: &core::cell::Cell<Option<wz_session_core::query_plane::UnsentFinal>>,
) -> bool {
    #[cfg(wz_owes_answers)]
    {
        let (held, due) = plane.with_holds(|holds| {
            let held = holds.place_of(generation, rid).is_some();
            let due = holds.keeping_finals(|holds| holds.end_owing(generation, rid, qos));
            (held, due)
        });
        match due {
            Some(qos) if !held => {
                leave_unheld_final(generation, rid, at, qos, left);
                false
            }
            Some(_) => true,
            None => false,
        }
    }
    #[cfg(not(wz_owes_answers))]
    {
        if let Some(qos) = plane.with_holds(|holds| holds.end_owing(generation, rid, qos)) {
            left.set(Some(wz_session_core::query_plane::UnsentFinal::of(
                generation, rid, at, qos,
            )));
        }
        false
    }
}

/// `keep_final`'s arm for a Final no row holds: left in `left` for the face's send place.
/// Cold and out of line, and of no kind of callbacks: no query reaches it (`keep_final`), so its
/// body is one copy for every engine, kept off the path every Final takes.
#[cfg(wz_owes_answers)]
#[cold]
#[inline(never)]
fn leave_unheld_final(
    generation: u64,
    rid: wz_session_core::wire_id::RequestId,
    at: usize,
    qos: wz_session_core::sample::QosLevel,
    left: &core::cell::Cell<Option<wz_session_core::query_plane::UnsentFinal>>,
) {
    left.set(Some(wz_session_core::query_plane::UnsentFinal::of(
        generation, rid, at, qos,
    )));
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
struct DirectSink<
    'a,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    engine: &'a Session<L, C, Abi>,
    records: ReadRecords<'a, L, C, Abi>,
    /// The row of the records' face, whose marks say what its link owes and whose send place the
    /// step's own writes are made under (`EventSink::sends`): the one the step turns, or, for a
    /// link that joined another row's face, that face's (`Self::row_of`).
    #[cfg(any(wz_owes_answers, wz_place_waits))]
    row: &'a DirectFace<L, C, Abi>,
    /// The row the step turns, whose records keep the answer its link's read owes, where it may be
    /// another than `row` or the build keeps no `row` (`Self::turned_row`).
    #[cfg(all(feature = "interest-answer", any(wz_face_joins, not(wz_owes_answers))))]
    turned: &'a DirectFace<L, C, Abi>,
    /// A group's: what each of its events is noted against before it is handed out. A link's
    /// records have none.
    #[cfg(feature = "group")]
    group: Option<GroupHold<L, C, Abi>>,
    /// The session's lock the step is made under where other threads reach the session and the
    /// step holds it: a group's, and a link's in the form whose values are all kept by that lock
    /// (`wz_one_lock`). Let go of while each record is handed out: a link's is taken again after
    /// it, a group's where its walk next reaches what the lock keeps (`EventSink::hold`).
    #[cfg(feature = "threads")]
    held: Option<super::CoreGuard<'a, L, C, Abi>>,
    /// Whether the next of its frame's Pushes is read alone to be kept (`Self::asks_repeats`): the
    /// first no one known was repeated by, so a frame of Pushes that say more than their keys apart
    /// costs one such read.
    #[cfg(wz_push_runs)]
    keeps_next: bool,
    /// The step's reading of the clock, in microseconds, made before its input was read: what the gets past their deadline are ended at before a reply or a
    /// Final is admitted (`Self::end_due_gets`). Zero, at which none is due, in a sink that is
    /// handed neither.
    #[cfg(feature = "query")]
    read_us: u64,
    /// Where a walk leaves the Request it read last as what it asks (`EventSink::ask_place`): a
    /// link's Query for its queryables to be called once the take of the link's input has returned,
    /// a group's or a kept one for its walk to hand. None while one is handed (`Self::hand_asked`),
    /// and in a sink whose step lends no Request (`Session::resume_answer_owed`).
    #[cfg(feature = "queryable")]
    asked: Option<&'a mut AskPlace>,
    /// Whether the sink is handed the units of one take (`EventSink::takes_units`), within which
    /// the hold of a Declare that called nothing is kept for the record after it
    /// (`Self::end_declare`).
    #[cfg(feature = "threads")]
    in_take: bool,
}

/// What the sink of a group's records holds beside a face's: the group's notes, which each event
/// is noted against before it is dispatched (its members, the asks of its members).
#[cfg(feature = "group")]
struct GroupHold<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    notes: super::group::GroupNotes<SinkOf<L>, C, GroupOf<L>, Abi>,
    /// Whether the engine's router holds the group (`Session::routes_groups`): its members'
    /// Pushes are the router's to route, not the session's to hand.
    #[cfg(feature = "router")]
    routes: bool,
    /// The member the records being handed came from, as the read named it ahead of their
    /// datagram: what the router is told a Push it routes came from.
    #[cfg(feature = "router")]
    source: Option<wz_session_core::session_zid::SessionZid>,
    /// Whether the step moved what the router is told of the group's members: one came or went,
    /// or one declared something (`Session::tell_group_members`, once the step is made).
    #[cfg(feature = "router")]
    moved: bool,
}

impl<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    DirectSink<'a, L, C, Abi>
{
    /// The sink of the records of the link `records` holds, which a step of its pump hands out,
    /// holding `held`, the session's lock the step is made under where it holds one.
    fn link(
        engine: &'a Session<L, C, Abi>,
        #[cfg(any(feature = "queryable", feature = "interest-answer", wz_place_waits))]
        face: &'a DirectFace<L, C, Abi>,
        records: &'a mut LinkRecords<C, SinkOf<L>, Abi>,
        #[cfg(feature = "query")] read_us: u64,
        #[cfg(feature = "queryable")] asked: Option<&'a mut AskPlace>,
        #[cfg(feature = "threads")] held: Option<super::CoreGuard<'a, L, C, Abi>>,
    ) -> Self {
        #[cfg(any(wz_owes_answers, wz_place_waits))]
        let row = Self::row_of(engine, face, records.face);
        #[cfg(not(feature = "group"))]
        let records = records.lend(
            #[cfg(feature = "queryable")]
            face.generation(),
            |actions| &**actions,
        );
        #[cfg(feature = "group")]
        let records = records.lend(
            #[cfg(feature = "queryable")]
            face.generation(),
            |actions| FaceSink::Link(&**actions),
        );
        Self {
            engine,
            records,
            #[cfg(any(wz_owes_answers, wz_place_waits))]
            row,
            #[cfg(all(feature = "interest-answer", any(wz_face_joins, not(wz_owes_answers))))]
            turned: face,
            #[cfg(feature = "group")]
            group: None,
            #[cfg(feature = "threads")]
            held,
            #[cfg(wz_push_runs)]
            keeps_next: true,
            #[cfg(feature = "query")]
            read_us,
            #[cfg(feature = "queryable")]
            asked,
            #[cfg(feature = "threads")]
            in_take: false,
        }
    }

    /// The row the step turns, whose records keep what its link's read owes its peer's Interests:
    /// `Self::row` where no link joins another row's face.
    #[cfg(feature = "interest-answer")]
    #[inline(always)]
    fn turned_row(&self) -> &'a DirectFace<L, C, Abi> {
        #[cfg(any(wz_face_joins, not(wz_owes_answers)))]
        {
            self.turned
        }
        #[cfg(not(any(wz_face_joins, not(wz_owes_answers))))]
        {
            self.row
        }
    }

    /// Say in the turned row's word whether its records keep an answer owed, after each step of the
    /// answers: a turn reads it there alone.
    #[cfg(feature = "interest-answer")]
    fn tell_answer_owed(&self) {
        self.turned_row()
            .words
            .owes
            .tell_answer(self.records.owed_answer.owes());
    }

    /// The row of `held`, the face the records of the row `face` name, the row the step turns: its
    /// own, found by the step and not again for each record. A link that joined the face of another
    /// row hands its records to that face, whose row is found once a sink.
    #[cfg(any(wz_owes_answers, wz_place_waits))]
    #[inline(always)]
    fn row_of(
        engine: &'a Session<L, C, Abi>,
        face: &'a DirectFace<L, C, Abi>,
        held: HeldFace,
    ) -> &'a DirectFace<L, C, Abi> {
        #[cfg(wz_face_joins)]
        let face = engine.direct.get(held.at()).unwrap_or(face);
        #[cfg(not(wz_face_joins))]
        let _ = engine;
        debug_assert_eq!(
            face.at(),
            held.at(),
            "the records of a step name the face of the sink's row"
        );
        face
    }

    /// The sink of the records of a group's session, `records`, each event noted against the
    /// group's notes before it is handed out: made where the step of the group's session is made,
    /// holding `held`, the session's lock the step is made under where other threads reach the
    /// session.
    #[cfg(feature = "group")]
    fn group(
        engine: &'a Session<L, C, Abi>,
        #[cfg(any(wz_owes_answers, feature = "interest-answer", wz_place_waits))]
        face: &'a DirectFace<L, C, Abi>,
        records: &'a mut super::group::GroupRecords<SinkOf<L>, C, GroupOf<L>, Abi>,
        #[cfg(feature = "query")] read_us: u64,
        #[cfg(feature = "queryable")] asked: &'a mut AskPlace,
        #[cfg(feature = "threads")] held: Option<super::CoreGuard<'a, L, C, Abi>>,
    ) -> Self {
        Self {
            engine,
            #[cfg(any(wz_owes_answers, wz_place_waits))]
            row: Self::row_of(engine, face, records.face),
            #[cfg(all(feature = "interest-answer", any(wz_face_joins, not(wz_owes_answers))))]
            turned: face,
            group: Some(GroupHold {
                notes: super::group::GroupNotes::of(records.actions),
                #[cfg(feature = "router")]
                routes: engine.routes_groups(),
                #[cfg(feature = "router")]
                source: None,
                #[cfg(feature = "router")]
                moved: false,
            }),
            records: records.lend(
                #[cfg(feature = "queryable")]
                records.generation(),
                FaceSink::Group,
            ),
            #[cfg(feature = "threads")]
            held,
            #[cfg(wz_push_runs)]
            keeps_next: false,
            #[cfg(feature = "query")]
            read_us,
            #[cfg(feature = "queryable")]
            asked: Some(asked),
            #[cfg(feature = "threads")]
            in_take: false,
        }
    }

    /// Whether the link this sink reads owes it answers it had no room for
    /// (`owed::OwesMark::owes`): the read goes on, and a Request it reads is kept for its dispatch
    /// once the link owes none (`Self::keep_request`), so a query is never refused for want of a
    /// row its own link's Finals hold, nor a reply dropped for room, while the peer's own answers
    /// and declarations are read as they come. A group's sink never keeps one: its answers wait on
    /// its row's send place or are dropped as its congestion drops them
    /// (docs/design/reader-stops-for-room.md).
    // One body for every asker, as each is a record's or a read's: copied into them it outweighs
    // the row's search it leaves out.
    #[cfg(wz_owes_answers)]
    #[inline(never)]
    fn owes_room(&self) -> bool {
        #[cfg(feature = "group")]
        if self.group.is_some() {
            return false;
        }
        self.row.words.owes.owes()
    }

    /// Whether the read of this sink's link stops before its next record
    /// (`Session::reads_stop_for_room`). A group's read never stops for room.
    #[cfg(wz_owes_answers)]
    fn stops_for_room(&self) -> bool {
        #[cfg(feature = "group")]
        if self.group.is_some() {
            return false;
        }
        self.engine.reads_stop_for_room(self.row.words.owes.word())
    }

    /// Whether the link this sink reads owes answers in a session that keeps no Request, its links
    /// datagrams alone (`parked::KeptRequests::keeps_none`): its read stops, and a Request is left
    /// in its datagram. Never in a session of streams, whose Requests are kept, nor of a group's.
    #[cfg(wz_owes_answers)]
    fn owes_unkept(&self) -> bool {
        self.engine.requests_kept.keeps_none() && self.owes_room()
    }

    /// Keep `to`, the Final of a Request this sink's read refused for want of a row, in the mark of
    /// its face (`owed::OwedAnswers::keep_refused`), with no lock and no wait: sent with what else
    /// the reader owes the face's link (`Session::send_answers_owed`), and the link's read stopped
    /// until it is (`Session::reads_stop_for_room`). One a group's mark has no slot for is dropped
    /// and counted as its congestion drops a reply.
    #[cfg(wz_owes_answers)]
    fn keep_refused(&self, to: wz_session_core::query_plane::UnsentFinal) {
        debug_assert_eq!(
            self.row.at(),
            to.place(),
            "a refused Final is kept by the face it is owed to"
        );
        #[cfg(feature = "group")]
        let dropped = self.group.is_some();
        #[cfg(not(feature = "group"))]
        let dropped = false;
        self.engine
            .answers_owed
            .keep_refused(&self.row.words.owes, to, dropped);
    }

    /// Keep the Request `record` lends, read under `held`, for its dispatch later, where the link
    /// owes answers it had no room for or Requests read before it are kept still: its key resolved
    /// now, so no declaration its peer makes or lets go of meanwhile names it another way
    /// (`parked`). The read stops before the store has no room for the next
    /// (`Self::takes_another`); one it has no room for even so, a key longer than the store is
    /// sized for, is refused, its Final left on the reader's stack as one refused for want of a row
    /// is (`RecordsLent::leave_refused`), and the read stops until it is sent. `held` handed back for a
    /// Request dispatched now: one the link owes nothing before, one whose key does not
    /// resolve, which its dispatch answers as it comes, and one of a session that keeps none, whose
    /// walk left it where it lay if it was to wait (`Self::leaves_request`).
    // Out of line: the key's room lies in this frame alone, not in the frame of every Request's
    // hand.
    #[cfg(wz_owes_answers)]
    #[inline(never)]
    fn keep_request(
        &mut self,
        mut held: LiveCore<'a, L, C, Abi>,
        record: &InPlaceRecord<'_, '_>,
    ) -> Option<LiveCore<'a, L, C, Abi>> {
        let engine = self.engine;
        let at = self.row.at();
        let Some(wire) = record.request_wire() else {
            return Some(held);
        };
        let link = self.row.words.gate.link();
        let kept = &engine.requests_kept;
        // One too long to keep was read where the link owed nothing (`Self::leaves_long_request`):
        // an answer owed since is one owed during its dispatch.
        if kept.keeps_none()
            || super::parked::too_long(wire.len())
            || (!self.owes_room() && !self.row.words.owes.word().keeps_requests())
        {
            return Some(held);
        }
        let from = super::parked::Origin {
            at,
            link,
            reliable: record.reliable(),
            priority: record.priority(),
        };
        let mut room = wz_session_core::wireexpr_resolve::KeyexprBuf::new();
        let took = {
            let mut hand = held.0.hand();
            let key = hand.request_key(self.records.face, record, &mut room);
            key.map(|key| kept.keep(from, key, wire, |at, link| engine.holds_link(at, link)))
        };
        match took {
            None => Some(held),
            Some(true) => {
                self.row.words.owes.keep_requests();
                None
            }
            Some(false) => {
                if let Some((rid, qos)) = wz_session_core::query::request_final(record) {
                    let qos = engine.wire_dialect.final_qos(qos);
                    self.records.leave_refused(rid, qos);
                }
                None
            }
        }
    }

    /// Mark the face as owed the Finals the dispatch of its records left in their queries' rows
    /// (`RecordsLent::left_unsent`), after it left them there, so the sender of the place's
    /// answers finds them (`Session::send_answers_owed`).
    #[cfg(wz_owes_answers)]
    fn mark_left_unsent(&self) {
        if self.records.left_unsent.take() {
            self.engine.answers_owed.mark_row(&self.row.words.owes);
        }
    }

    /// Hand the Requests the reader kept for this sink's link (`Self::keep_request`) in the order
    /// they came, each as its read would have handed it, until the link owes answers again or the
    /// session closed: made before the link's input is read, so none it reads goes before them.
    #[cfg(wz_owes_answers)]
    fn hand_kept(&mut self) {
        let engine = self.engine;
        let (at, link) = (self.row.at(), self.row.words.gate.link());
        while !engine.closed.load(Ordering::Acquire) && !self.owes_room() {
            let Some(lent) = engine.requests_kept.lend_first(at, link) else {
                // Cleared before the store is asked again: one another read of the face kept
                // meanwhile is handed here, or sets the bit after this.
                if self
                    .row
                    .words
                    .owes
                    .kept_none(|| engine.requests_kept.holds_at(at, link))
                {
                    continue;
                }
                return;
            };
            let mut walk = wz_session_core::driver_loop::LentWalk::kept(
                lent.wire,
                lent.key,
                lent.reliable,
                lent.priority,
            );
            let _ = self.walk_lent(&mut walk);
            drop(lent);
            if let Some(to) = self.records.refused.take() {
                self.keep_refused(to);
            }
            self.mark_left_unsent();
            engine.send_answers_owed();
        }
    }

    /// The session for the dispatch of one record or event: the hold the step is made under, where
    /// it holds one (a group's, and a link's in the one-lock form), handed to the dispatch rather
    /// than let go of and taken again, else a take of its own (`Session::live`). The step takes its
    /// hold again after it (`Self::take_again`). A closed session hands nothing.
    // Out of line: every record's arm and every event's dispatch share one copy of both takes.
    #[inline(never)]
    fn take_session(&mut self) -> Option<LiveCore<'a, L, C, Abi>> {
        #[cfg(feature = "threads")]
        if let Some(held) = self.take_held() {
            if self.engine.closed.load(Ordering::Acquire) {
                return None;
            }
            return Some(super::LiveCore::of(held));
        }
        self.engine.live()
    }

    /// Let go of the hold the step is made under, and whether there was one: at the step's end,
    /// for a wait in a group's receive, and for an arm that takes a send place before the
    /// session's lock, as every send on the place takes them, the step taking it again after it
    /// (`Self::take_again`).
    #[cfg(feature = "threads")]
    fn let_go(&mut self) {
        drop(self.take_held());
    }

    /// The hold the step is made under, no longer one kept between two declarations
    /// (`Self::end_declare`).
    #[cfg(feature = "threads")]
    #[inline(always)]
    fn take_held(&mut self) -> Option<super::CoreGuard<'a, L, C, Abi>> {
        let held = self.held.take();
        if held.is_some() {
            self.tells_run(false);
        }
        held
    }

    /// Tell the publishes of other threads whether the hold this thread has is one of a run of
    /// declarations, which waits on nothing and is let go of for a thread asleep on it
    /// (`Session::live_to_publish`): told under the hold, and taken back before it is let go of.
    /// Only a build whose droppable publish asks the faces for room behind another hold reads it.
    #[cfg(feature = "threads")]
    #[inline(always)]
    fn tells_run(&self, run: bool) {
        #[cfg(all(feature = "push", feature = "tx-held-wait"))]
        self.engine.declares_run.store(run, Ordering::Relaxed);
        #[cfg(not(all(feature = "push", feature = "tx-held-wait")))]
        let _ = run;
    }

    /// Begin the dispatch of a Declare under the hold its record took (`Self::tells_run`).
    #[inline(always)]
    fn begin_declare(&self) {
        #[cfg(feature = "threads")]
        if self.in_take {
            self.tells_run(true);
        }
    }

    /// End `held`, the hold a Declare was dispatched under and that called nothing of the program.
    /// Within a take of units it is kept for the record after it, which takes it over
    /// (`Self::take_session`), so a peer's run of declarations is read under one take of the lock
    /// and what the session publishes is published as the run ends. Let go of before any other
    /// record is handed (`Self::record`) and as the take ends (`EventSink::takes_units`), so it is
    /// never held while the link is read. Asked after each Declare whether a thread waits for it,
    /// which is then let in there: how long a send waits is no matter of how many units the link
    /// holds. A get the Declare ended is handed out here.
    #[cfg(feature = "threads")]
    #[inline(always)]
    fn end_declare(&mut self, mut held: LiveCore<'a, L, C, Abi>) {
        #[cfg(all(test, feature = "std", feature = "push"))]
        if self.in_take {
            self.engine.takes.declare_ends();
        }
        if !self.in_take || held.is_awaited() {
            self.tells_run(false);
            self.engine.end_held(held);
            return;
        }
        let ended = self.engine.ended_gets(&mut held.0);
        if ended.is_none() {
            self.held = Some(held.into_guard());
            return;
        }
        self.tells_run(false);
        drop(held);
        self.engine.end_gets(ended);
    }

    /// See the build with threads: one without has no lock to keep.
    #[cfg(not(feature = "threads"))]
    #[inline(always)]
    fn end_declare(&mut self, held: LiveCore<'a, L, C, Abi>) {
        self.engine.end_held(held);
    }

    /// Take the session's lock again where the step let go of it since: by the out-of-line take
    /// (`Session::lock_called`), as the take itself costs tens of instructions beside which the
    /// call is small, and each site of the hand that takes the lock again is not written out with
    /// it.
    #[cfg(all(feature = "threads", any(feature = "group", wz_one_lock)))]
    fn take_again(&mut self) {
        if self.held.is_none() {
            #[cfg(all(feature = "group", test))]
            if self.group.is_some() {
                self.engine
                    .takes
                    .group_retakes
                    .fetch_add(1, Ordering::Relaxed);
            }
            self.held = Some(self.engine.lock_called());
        }
    }

    /// Whether this is a link's sink whose step is made under the session's lock, which holds it
    /// again after each record and event (`Self::take_again`): nothing of a link's walk asks for
    /// the lock where it reaches what the lock keeps, as a group's does (`EventSink::hold`).
    #[cfg(wz_one_lock)]
    fn link_held(&self) -> bool {
        #[cfg(feature = "group")]
        if self.group.is_some() {
            return false;
        }
        self.held.is_some()
    }

    /// The member of a group the record being handed came from, as the group's read named it
    /// (`group::GroupNotes::sender`); `None` for a link's record, which came from its face's one
    /// peer.
    #[cfg(wz_group_senders)]
    fn sender(&self) -> Option<wz_session_core::session_zid::SessionZid> {
        self.group.as_ref().and_then(|group| group.notes.sender())
    }

    /// Route `record` where it is a Push or a Request a member sent on a group the engine's router
    /// holds (`Session::routes_groups`), as the router routes what its multicast face brings in
    /// (`FaceRouter::route_mcast_ingress` and `route_mcast_ingress_request`): to the session it
    /// hosts, to the node's clients and on to the nodes it federates with, and to no group. A
    /// Request's replies are the router's to drop, as no face of it reaches the member that asked.
    /// Routed with the session's lock let go of, as the router's tables are never taken under it.
    /// Whether the record was the router's: such a record of such a group always is, one the owned
    /// projection refuses dropped as the router would drop it; any other record, and every record
    /// of a link or of a group the router does not hold, is handed by its kind.
    #[cfg(all(feature = "group", feature = "router"))]
    fn routes_group_record(&mut self, record: &InPlaceRecord<'_, '_>) -> bool {
        let Some(source) = self
            .group
            .as_ref()
            .filter(|group| group.routes)
            .map(|group| group.source)
        else {
            return false;
        };
        if !matches!(record.kind(), RecordKind::Push | RecordKind::Request) {
            return false;
        }
        let engine = self.engine;
        let Some(router) = engine.router() else {
            return false;
        };
        let Some(message) = record.to_message() else {
            return true;
        };
        #[cfg(feature = "threads")]
        self.let_go();
        match &message {
            wz_session_core::network_message::NetworkMessage::Push(push) => router
                .route_mcast_ingress(record.priority(), record.reliable(), push, source.as_ref()),
            wz_session_core::network_message::NetworkMessage::Request(request) => {
                router.route_mcast_ingress_request(record.reliable(), request, source.as_ref())
            }
            _ => {}
        }
        true
    }

    /// Say in the log that the walk passed over `undecoded`, a message of a kind the build does not
    /// read: under the hold the step is made under where it has one, else a take of its own. A
    /// closed session says nothing.
    #[cold]
    #[inline(never)]
    fn tell_undecoded(&mut self, undecoded: wz_session_core::dropped::Undecoded) {
        let what = wz_session_core::dropped::Dropped::Undecoded(undecoded);
        let face = self.records.face;
        #[cfg(wz_group_senders)]
        let sender = self.sender();
        // A group's walk reaches what the lock keeps after an event, so its hold stands after it.
        #[cfg(all(feature = "group", feature = "threads"))]
        self.hold();
        #[cfg(feature = "threads")]
        if let Some(held) = self.held.as_mut() {
            super::dropped::tell(
                &mut held.0,
                face,
                #[cfg(wz_group_senders)]
                sender,
                what,
            );
            return;
        }
        if let Some(mut held) = self.engine.live() {
            super::dropped::tell(
                &mut held.0,
                face,
                #[cfg(wz_group_senders)]
                sender,
                what,
            );
        }
    }

    /// Whether the step this sink handed out moved what the router is told of the group's members.
    #[cfg(all(feature = "group", feature = "router"))]
    fn group_moved(&self) -> bool {
        self.group.as_ref().is_some_and(|group| group.moved)
    }

    /// The end of the walk a group's sink was the hand of (`Session::step_group`): the session's
    /// lock let go of, the records' run ended, and the router told what the step moved of the
    /// group's members, with the lock let go of, as the router's tables are never taken under it.
    #[cfg(feature = "group")]
    fn group_walked(mut self) {
        #[cfg(feature = "threads")]
        self.let_go();
        self.end_records();
        #[cfg(feature = "router")]
        if self.group_moved() {
            self.engine.tell_group_members();
        }
    }

    /// Whether this is a group's sink whose step holds the session's lock: what the tests count
    /// the let-gos of.
    #[cfg(all(feature = "group", feature = "threads", test))]
    fn group_held(&self) -> bool {
        self.group.is_some() && self.held.is_some()
    }

    /// The end of a run of Pushes, which the tests count: at the end of the frame, or before the
    /// first record of it that is not a Push (`within_frame`), the count that tells a test that a
    /// Push and the record after it came in one frame. A Push stages nothing for its face's peer and
    /// a callback sends what it sends in its own call, so a run owes nothing at its end.
    #[cfg(all(test, feature = "std", feature = "queryable"))]
    fn end_push_run(&mut self, within_frame: bool) {
        if core::mem::take(&mut *self.records.after_pushes) && within_frame {
            // Counted under the step's hold where it has one, else a take of the lock no count of
            // the session's takes sees: the test's own.
            #[cfg(feature = "threads")]
            if let Some(held) = self.held.as_mut() {
                held.0.delivery.counts.count_run_ended_within_frame();
                return;
            }
            self.engine
                .lock()
                .0
                .delivery
                .counts
                .count_run_ended_within_frame();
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
        // An event of the link may change what its Pushes are read by.
        #[cfg(wz_push_runs)]
        self.records.repeats.forget();
        #[cfg(all(test, feature = "std", feature = "queryable"))]
        self.end_push_run(true);
        let Some(mut held) = self.take_session() else {
            return;
        };
        // A member that came or went is held untold in its row of the group's member table, for
        // the watchers of the faces the hand-out below tells.
        #[cfg(all(feature = "group", feature = "connectivity"))]
        if let Some(group) = &self.group {
            let at = self.records.face.at();
            group.notes.tell_member(&event, &held.0.watchers, at);
        }
        self.engine
            .dispatch_records(&mut held, &self.records, event);
        // What the event owes the program is called by this read with the session free: the gets
        // it ended, a Final of it ending a get's last leg, handed out now and not at a later look
        // at the face, which a face that brings nothing more may not make before the get's
        // deadline; a group's member that came or went, what the declaration watches heard.
        self.engine.end_held(held);
        self.engine.tell_faces();
        self.engine.tell_decl_watches();
    }

    /// Hand out the retraction of every declaration the group's member tagged `sender`, which
    /// left, still held, each as a record the member sent.
    // Out of line: a departure is never a record's path.
    #[cfg(feature = "group")]
    #[inline(never)]
    fn retract_member(&mut self, sender: u64) {
        let face = self.records.face;
        let mut rows = wz_session_core::multicast_member_scope::MemberRows::of(sender);
        while let Some(retraction) = self
            .engine
            .live()
            .and_then(|mut held| held.0.hand().next_member_row(face, &mut rows))
        {
            retraction.lend(|record| self.hand_record(RecordKind::Declare, record));
        }
    }

    /// Hand `record`, a record of a frame lent where it lies, by its kind `kind`
    /// ([`Self::on_record`]), and tell the declaration watches after it what its dispatch held for
    /// them.
    #[inline(always)]
    fn hand_record(&mut self, kind: RecordKind, record: InPlaceRecord<'_, '_>) {
        // Only the link's own records write its peer's naming, and a Push writes none of it.
        #[cfg(wz_push_runs)]
        if !keeps_pushes_known(kind) {
            self.records.repeats.forget();
        }
        // A Push is one of the run; any other record ends it.
        #[cfg(all(test, feature = "std", feature = "queryable"))]
        if kind != RecordKind::Push {
            self.end_push_run(true);
        }
        #[cfg(test)]
        let holds = || {
            let takes = &self.engine.takes;
            #[cfg(feature = "query")]
            let walked = takes.ended_walk_holds.load(Ordering::Relaxed);
            #[cfg(not(feature = "query"))]
            let walked = 0;
            takes.core.load(Ordering::Relaxed).wrapping_sub(walked)
        };
        #[cfg(test)]
        let before = holds();
        let watched = self.on_record(kind, &record);
        #[cfg(test)]
        {
            let took = holds().wrapping_sub(before);
            let takes = &self.engine.takes;
            takes.record_hands[kind as usize].fetch_add(1, Ordering::Relaxed);
            takes.record_holds[kind as usize].fetch_max(took, Ordering::Relaxed);
        }
        if watched && self.engine.owes_decl_watches() {
            // The program is told with the session free.
            #[cfg(feature = "threads")]
            self.let_go();
            self.engine.tell_decl_watches();
        }
    }

    /// Whether this step hands Pushes it knows by their bytes (`repeats`): a link's, made with
    /// nothing of the session held, of a session that judges no record by itself and of a path whose
    /// samples no dispatch task hands, past whose lane one handed here would go.
    #[cfg(wz_push_runs)]
    fn reads_repeats(&self) -> bool {
        #[cfg(feature = "group")]
        if self.group.is_some() {
            return false;
        }
        #[cfg(test)]
        if self.engine.takes.repeats_off.load(Ordering::Relaxed) {
            return false;
        }
        #[cfg(feature = "interceptors")]
        if !self.engine.ingress.is_empty() {
            return false;
        }
        #[cfg(feature = "link-dispatch")]
        if self
            .engine
            .paths
            .dispatch_of_row(self.records.face.at())
            .is_some()
        {
            return false;
        }
        #[cfg(feature = "threads")]
        let free = self.held.is_none();
        #[cfg(not(feature = "threads"))]
        let free = true;
        free
    }

    /// Whether the face this step's records go to reads over its one link: no link of another row
    /// stands joined to it. What a read keeps of the peer's naming holds only while the peer names
    /// over one link, whose records that read alone reads; a peer of two links declares on either,
    /// so what was kept before the last link that joined is forgotten here, gone again or not.
    #[cfg(all(wz_face_joins, wz_push_runs))]
    fn one_link(&mut self) -> bool {
        let Some(row) = self.engine.direct.get(self.records.face.at()) else {
            return true;
        };
        // The links standing first: none standing after one went is read past the join that one
        // counted, so the count read after it has moved.
        let one = row.words.joined_links.load(Ordering::Acquire) == 0;
        let joins = row.words.joins.load(Ordering::Acquire);
        self.records.repeats.joined_at(joins);
        one
    }

    /// The Declare's own entry: the peer's aliases and the declaration planes, and what they staged
    /// sent after it. A token's record alone is lent, in a room of its own. Whether it was
    /// dispatched (`Self::on_record`): a closed session hands it nothing.
    #[inline(always)]
    fn on_declare(&mut self, record: &InPlaceRecord<'_, '_>) -> bool {
        let Some(declare) = record.lent_declare() else {
            return false;
        };
        // Used in the place it is taken to: a hold moved is written again and asked again whether
        // it is one, for each Declare of a peer's run.
        let mut taken = self.take_session();
        #[cfg(feature = "liveliness")]
        let token = DeclKind::named_by(&declare.view().body) == Some(DeclKind::Token);
        let Some(held) = &mut taken else {
            return false;
        };
        #[cfg(feature = "liveliness")]
        if token {
            self.declare_token(&mut taken, declare);
        } else {
            self.declare(&mut held.0, declare, None);
        }
        #[cfg(not(feature = "liveliness"))]
        self.declare(&mut held.0, declare);
        if let Some(held) = taken {
            self.end_declare(held);
        }
        true
    }

    /// The one dispatch of a record, as zenoh-pico's switches on the record's tag once
    /// (`vendor/zenoh-pico/src/session/rx.c` @ `switch (msg->_tag) {`): one match, the session
    /// taken once for the record, each arm the one plane that reads the kind, which lets the
    /// session go before it calls what the record reached. Whether the record was dispatched to the
    /// planes the declaration watches hear, which may have held events for them: the caller tells
    /// them with the session free (`Session::tell_decl_watches`).
    // Inlined in each kind's hand, where the matches on `kind` leave its arm alone.
    #[inline(always)]
    fn on_record(&mut self, kind: RecordKind, record: &InPlaceRecord<'_, '_>) -> bool {
        // The end of the peer's initial declarations, and each declaration before it, is noted on
        // its link's session before the Declare is dispatched: the gate of the link's next frame
        // and the `lose-link` time read it. A build that reads neither notes nothing.
        if wz_session_core::sn::PEER_SYNC_IS_READ && kind == RecordKind::Declare {
            self.records.answer.note_peer_final(*record);
        }
        // Kept before anything answers it, so the declarations its answer names are told to the
        // link as the Interest asks.
        #[cfg(feature = "keyexpr-declare-on-interest")]
        if kind == RecordKind::Interest && self.records.answer.keeps_peer_key_interests() {
            self.note_key_interest(record);
        }
        match kind {
            // A mesh's topology is the routing host's, which reads it beside the session; a build
            // that gossips reads it under the session's lock below.
            #[cfg(not(feature = "gossip"))]
            RecordKind::Oam => return false,
            // A group's member is answered from the session's tables whatever the face answers.
            #[cfg(feature = "group")]
            RecordKind::Interest if self.group.is_some() => return self.answer_member(record),
            // A link whose session answers no peer's Interest (a build without `interest-answer`,
            // or the session's policy of that name off) drops it unread, the session not taken,
            // as zenoh-pico's unicast session answers none; a build that routes keeps a client's
            // FUTURE half of it all the same, unanswered, for its router (`Self::keep_client_interest`).
            RecordKind::Interest if !self.engine.answers_link_interests() => {
                #[cfg(feature = "keeps-client-interests")]
                self.keep_client_interest(record);
                return false;
            }
            // A link's Interest is answered under the face's send place, which is taken before the
            // session's lock.
            #[cfg(all(feature = "interest-answer", wz_place_waits))]
            RecordKind::Interest => return self.answer_link_interest(record),
            // A build without queryables drops a peer's Request unread, the session not taken:
            // nothing of the session answers it, as zenoh-pico's without them drops a query
            // (`vendor/zenoh-pico/src/session/rx.c` @
            // `_Z_DEBUG("_Z_REQUEST_QUERY dropped, queryables not supported");`), so no plane
            // stages a reply or a Final for it. A publication's Request is no query: its body is
            // the subscribers' (`Self::publish_request`), and its request id is left unanswered, as
            // no plane of this build writes a Final.
            #[cfg(not(feature = "queryable"))]
            RecordKind::Request => {
                #[cfg(feature = "push")]
                self.publish_request(record);
                return false;
            }
            // A publication's subscribers are handed it before its Final is owed, as zenoh-pico's
            // receive triggers them before it answers the request id; the session is taken again
            // for that Final.
            #[cfg(all(feature = "queryable", feature = "push"))]
            RecordKind::Request if record.carries_publication() => self.publish_request(record),
            // A build that asks no get keeps no row a reply or its Final reaches, so nothing of the
            // session reads either and the session is not taken.
            #[cfg(not(feature = "query"))]
            RecordKind::Response | RecordKind::ResponseFinal => return false,
            #[cfg(all(test, feature = "std", feature = "queryable"))]
            RecordKind::Push => *self.records.after_pushes = true,
            _ => {}
        }
        if kind == RecordKind::Declare {
            return self.on_declare(record);
        }
        // A closed session hands the record nothing. Only the arms that write through the hold take
        // it mutably, and a build may leave out all of them.
        let Some(held) = self.take_session() else {
            return false;
        };
        match kind {
            // Handed to its subscribers one row at a time (`push::receive`); a build without the
            // Push hands a peer's to no one.
            #[cfg(not(feature = "push"))]
            RecordKind::Push => {
                drop(held);
                false
            }
            #[cfg(feature = "push")]
            RecordKind::Push => {
                #[cfg(test)]
                self.engine
                    .takes
                    .pushes_handed
                    .fetch_add(1, Ordering::Relaxed);
                self.engine
                    .hand_lent_push_held(held, self.records.face, record);
                false
            }
            #[cfg(feature = "queryable")]
            RecordKind::Request => {
                // A query by an id of the shared dictionary is kept before any queryable is handed
                // it, so its replies mirror its key form, whether it is dispatched now or kept.
                self.records
                    .note_requests(&IterationEvent::InPlace(*record));
                #[cfg(wz_owes_answers)]
                if let Some(held) = self.keep_request(held, record) {
                    self.request(held, record);
                }
                #[cfg(not(wz_owes_answers))]
                self.request(held, record);
                // The Final the Request owes, or was refused with, is sent now the session's lock is
                // let go of, before the next record is read.
                #[cfg(not(wz_owes_answers))]
                if let Some(to) = self.records.refused.take() {
                    self.engine.send_final(self.records.generation, to);
                }
                // A refused Request's Final is kept in its face's mark now the session's lock is let
                // go of, before what the reader owes is sent.
                #[cfg(wz_owes_answers)]
                let refused = self.records.refused.take();
                #[cfg(wz_owes_answers)]
                if let Some(to) = refused {
                    self.keep_refused(to);
                }
                // The Final the Request owes, left in its row under the session's lock, leaves
                // before the next record is read: left there for the end of the step, the rows of
                // the Requests read so far would be taken when the step's next one arrives, and
                // a step that reads more of them than the session holds Finals would refuse the
                // rest. A Request read while the link owes what it had no room for is kept for its
                // dispatch once it owes none (`DirectSink::keep_request`).
                #[cfg(wz_owes_answers)]
                {
                    self.mark_left_unsent();
                    self.engine.send_answers_owed();
                    // Counted once what the refusal left is sent or kept, as a test reads it.
                    #[cfg(test)]
                    if refused.is_some() {
                        self.engine
                            .takes
                            .refusals_answered
                            .fetch_add(1, Ordering::Relaxed);
                    }
                    #[cfg(not(test))]
                    let _ = refused;
                }
                false
            }
            // Read by the pending gets alone. A get past its deadline ends before either is
            // admitted (`Self::end_due_gets`). A Response's get so ended is handed out
            // after the reply's call. The leg a ResponseFinal ends is the session's own ask and
            // stages nothing for the face's peer; the get it ends is read off this hold and handed
            // out once the hold is let go of, before the records that follow it.
            #[cfg(feature = "query")]
            RecordKind::Response | RecordKind::ResponseFinal => {
                let mut held = held;
                self.end_due_gets(&mut held.0, record);
                let face = self.records.face;
                #[cfg(wz_group_senders)]
                let sender = self.sender();
                super::dropped::tell_unasked(
                    &mut held.0,
                    face,
                    #[cfg(wz_group_senders)]
                    sender,
                    record,
                );
                if kind == RecordKind::Response {
                    let ended = self.engine.ended_gets(&mut held.0);
                    self.engine.hand_reply(
                        held,
                        face,
                        #[cfg(wz_group_senders)]
                        sender,
                        record,
                    );
                    self.engine.end_gets(ended);
                } else {
                    held.0.hand().dispatch_reply(
                        face,
                        #[cfg(wz_group_senders)]
                        sender,
                        record,
                    );
                    self.engine.end_held(held);
                }
                false
            }
            // Returned before the session was taken.
            RecordKind::Declare => false,
            // The Interest's own arm: answered from the session's tables as it is read.
            #[cfg(all(feature = "interest-answer", not(wz_place_waits)))]
            RecordKind::Interest => {
                let mut held = held;
                self.engine.step_link_answer(
                    &mut held,
                    &self.records.answer,
                    self.records.face,
                    Some(record),
                    &mut *self.records.owed_answer,
                );
                self.tell_answer_owed();
                false
            }
            // Returned before the session was taken.
            #[cfg(any(not(feature = "interest-answer"), wz_place_waits))]
            RecordKind::Interest => false,
            // Returned before the session was taken.
            #[cfg(not(feature = "gossip"))]
            RecordKind::Oam => false,
            // A topology list a peer's gossip sends, handed to the session's gossip; what it
            // answers is owed the faces it is for, and the nodes it names the session's own turn.
            #[cfg(feature = "gossip")]
            RecordKind::Oam => {
                let mut held = held;
                let core = &mut held.0;
                core.engine.hear_gossip(self.records.face.id(), record);
                self.engine.gossip_owes_faces(core);
                false
            }
            // Returned before the session was taken.
            #[cfg(not(feature = "queryable"))]
            RecordKind::Request => false,
            #[cfg(not(feature = "query"))]
            RecordKind::Response | RecordKind::ResponseFinal => false,
        }
    }

    /// End the gets whose deadline passed, under the hold `session` that hands a get `record`, an
    /// answer from another node, next. By the step's own reading of the clock, made before the
    /// record was read, unless the record tells an error: a node tells a query's timeout once its
    /// own deadline for the query passed, which comes no earlier than the get's
    /// (`leg_deadline_us`) but may come after that reading, and admitted while the get still stood
    /// it would reach the get as a reply ahead of the timeout the get's own sweep tells, two
    /// timeouts for one get. So an error is admitted by the clock read now. What it ended the hold
    /// reads with the rest it ended (`Session::ended_gets`).
    #[cfg(feature = "query")]
    #[inline(always)]
    fn end_due_gets(&self, session: &mut EngineState<L, C, Abi>, record: &InPlaceRecord<'_, '_>) {
        let now_us = if record.tells_error() {
            session.now_us()
        } else {
            self.read_us
        };
        session.time_out_gets(now_us);
    }

    /// A group member's Interest, answered on the group from the session's tables and handed to
    /// no plane (`Dispatch::member_ask`): under the group row's send place and the session's lock,
    /// taken as every send on the row takes them (`PlaceTurn`), with the read's slot held, so
    /// the answer is written under that place whole or up to the reply its socket refused, and
    /// owed from there (`group::GroupNotes::answer_member`). Where the session answers an id once
    /// while its answer is owed (`repeated-current-interest`), the answer is put off to the end of
    /// its frame instead (`group::GroupNotes::put_off_member`), by a closure of its own, and an
    /// Interest that asks no CURRENT half lets go of the one of its member's id. A closed session
    /// answers nothing.
    #[cfg(feature = "group")]
    fn answer_member(&mut self, record: &InPlaceRecord<'_, '_>) -> bool {
        let Some(group) = &self.group else {
            return false;
        };
        if !group.notes.answers_interests() {
            return false;
        }
        #[cfg(feature = "threads")]
        self.let_go();
        let Some(group) = &self.group else {
            return false;
        };
        let notes = &group.notes;
        let face = self.records.face;
        // Chosen before either closure is made: neither carries the other's code, and a build
        // without `answer-once` makes the first alone.
        let once = super::replay::ANSWER_ONCE_ALLOWED && self.engine.answers_current_once();
        let mut turn = self.engine.place_turn();
        let (key, mut session) = turn.split();
        if !once {
            notes.hold_row(
                key,
                super::group::LendTx::new(&mut |tx| {
                    // Every Interest but its end, the CURRENT half answered or not.
                    if record
                        .interest()
                        .is_some_and(|asked| asked.c() || asked.f())
                    {
                        tx.join_ahead();
                    }
                    if let Some(mut held) = session.live() {
                        held.0.hand().member_ask(face, record, |tables, ask| {
                            notes.answer_member(tx, tables, ask);
                        });
                    }
                }),
            );
            return false;
        }
        notes.hold_row(
            key,
            super::group::LendTx::new(&mut |tx| {
                if record
                    .interest()
                    .is_some_and(|asked| asked.c() || asked.f())
                {
                    tx.join_ahead();
                }
                if let Some(mut held) = session.live() {
                    if let Some(asked) = record.interest().filter(|asked| !asked.c()) {
                        notes.let_go_member_ask(record.sender(), asked.interest_id);
                    }
                    held.0.hand().member_ask(face, record, |tables, ask| {
                        notes.put_off_member(tx, tables, ask, record.sender());
                    });
                }
            }),
        );
        false
    }

    /// A linked peer's Interest, answered under the face's send place and then the session's
    /// lock, as every send on the face takes them (`Self::answer_under_place`). A send of the
    /// program's writes its burst on the link under that place alone, after it let go of the
    /// session's lock (`src/engine/plan.rs`): an answer written under the lock alone would open,
    /// fill and flush the link's batch while that burst writes it, and either's messages would be
    /// lost or sent twice.
    #[cfg(all(feature = "interest-answer", wz_place_waits))]
    #[inline(never)]
    fn answer_link_interest(&mut self, record: &InPlaceRecord<'_, '_>) -> bool {
        #[cfg(feature = "threads")]
        self.let_go();
        self.answer_under_place(Some(record));
        false
    }

    /// Write what a peer's Interests are answered with under the holds every send on the face
    /// takes: the session's send lock where the faces share it and the face's send place, each
    /// tried, then the session's lock. `asked` is an Interest as it
    /// came in, read beside what the face owes; with none, what is left of the answer owed
    /// (`FaceRecords::owed_answer`) goes on from where it stopped. What another send
    /// holds is not waited for: the answer is kept owed from where it stands, nothing written, and
    /// the walk's end has the holder wake this read (`Session::waits_holder`). A face whose place
    /// holds no link has no such writer and is written as it is. A closed session writes nothing and keeps
    /// nothing owed.
    // One body for an Interest and for the rest of an answer: the holds are made in one place.
    #[cfg(feature = "interest-answer")]
    #[inline(never)]
    fn answer_under_place(&mut self, #[cfg(wz_place_waits)] asked: Option<&InPlaceRecord<'_, '_>>) {
        let engine = self.engine;
        #[cfg(wz_place_waits)]
        let face = engine.direct.get(self.records.face.at());
        // Before the place, as every send takes them: an operation that holds the send lock finds
        // every place free (`found_held`), and what it could not write there would be lost.
        #[cfg(wz_send_lock)]
        let send = engine.try_send_for_read();
        #[cfg(wz_send_lock)]
        let place = if send.is_none() {
            Lend::Held
        } else {
            face.map_or(Lend::Empty, |face| face.site.try_hold_send())
        };
        #[cfg(all(wz_place_waits, not(wz_send_lock)))]
        let place = face.map_or(Lend::Empty, |face| face.site.try_hold_send());
        #[cfg(wz_place_waits)]
        let leave = LinkWriter::of(&place);
        // Worked where the face's records keep it, lent to the step: not taken out and written back.
        let owed = &mut *self.records.owed_answer;
        match engine.live() {
            Some(mut held) => engine.step_link_answer(
                &mut held,
                &self.records.answer,
                self.records.face,
                #[cfg(wz_place_waits)]
                asked,
                #[cfg(not(wz_place_waits))]
                None,
                owed,
                #[cfg(wz_place_waits)]
                leave.as_ref(),
            ),
            None => *owed = super::replay::OwedAnswers::default(),
        }
        self.tell_answer_owed();
    }

    /// A client's Interest of a link whose session answers none, its FUTURE half kept unanswered
    /// for the router the session may make (`EngineHalf::keeps_client_interests`), under the
    /// session's lock alone, since nothing of it is written to the link. A closed session keeps
    /// nothing.
    #[cfg(feature = "keeps-client-interests")]
    #[inline(never)]
    fn keep_client_interest(&mut self, record: &InPlaceRecord<'_, '_>) {
        let engine = self.engine;
        if let Some(mut held) = self.take_session() {
            engine.keep_client_interest(&mut held, &self.records, record);
        }
    }

    /// A peer's Interest in key expressions read into what its link keeps of them
    /// (`Dispatch::note_key_interest`), under the session's lock alone, since nothing of it is
    /// written to the link; the lock is let go of after, and taken again by what answers the
    /// Interest. A closed session keeps nothing.
    #[cfg(feature = "keyexpr-declare-on-interest")]
    #[inline(never)]
    fn note_key_interest(&mut self, record: &InPlaceRecord<'_, '_>) {
        let engine = self.engine;
        if let Some(mut held) = self.take_session() {
            engine.note_key_interest(&mut held, &self.records, record);
        }
    }

    /// Go on with what is left of the answer to a peer's Interest this sink's link had no room
    /// for, or whose face's place another send held (`FaceRecords::owed_answer`), under the holds
    /// its first part was written under (`Self::answer_under_place`). What is left again stays for
    /// the next walk; a closed session lets it go.
    #[cfg(feature = "interest-answer")]
    fn resume_answer(&mut self) {
        if !self.records.owed_answer.owes() {
            return;
        }
        self.answer_under_place(
            #[cfg(wz_place_waits)]
            None,
        );
    }

    /// Write the answers the frame just read put off to its end, where its session answers an id
    /// once while its answer is owed (`repeated-current-interest`): a group's under its row's send
    /// place (`Session::answer_owed`), a link's under its face's (`Self::answer_under_place`),
    /// the step's hold let go of first, as each takes the session's lock after its place, and a
    /// link's taken again after it where the step is made under it.
    #[cfg(any(feature = "interest-answer", feature = "group"))]
    #[inline(never)]
    fn answer_put_off(&mut self) {
        // A group's records owe through its notes, and never through the link's mark.
        #[cfg(feature = "group")]
        if self
            .group
            .as_ref()
            .is_some_and(|group| group.notes.take_put_off())
        {
            #[cfg(feature = "threads")]
            self.let_go();
            if let Some(group) = &self.group {
                self.engine.answer_owed(&group.notes);
            }
        }
        #[cfg(feature = "interest-answer")]
        if self.records.owed_answer.put_off.any() {
            #[cfg(wz_one_lock)]
            let link_held = self.link_held();
            #[cfg(feature = "threads")]
            self.let_go();
            self.answer_under_place(
                #[cfg(wz_place_waits)]
                None,
            );
            #[cfg(wz_one_lock)]
            if link_held {
                self.take_again();
            }
        }
    }

    /// Hand `record` where it is a Push and the step is made under a hold of the session's lock,
    /// whether it was: under that hold, which its hand lets go of before the first callback, so
    /// the session is taken once for it, not let go of and taken again around it.
    #[inline(always)]
    fn record_under_hold(&mut self, kind: RecordKind, record: &InPlaceRecord<'_, '_>) -> bool {
        #[cfg(all(feature = "threads", feature = "push"))]
        if kind == RecordKind::Push {
            if let Some(held) = self.held.take() {
                self.hand_push_held(held, record);
                return true;
            }
        }
        #[cfg(not(all(feature = "threads", feature = "push")))]
        let _ = (kind, record);
        false
    }

    /// A group's Push under `held`, the hold its step is made under (`Self::record`), as
    /// [`Self::on_record`] hands one under its own take; counted as `Self::hand_record`
    /// counts each record, with no take of its own. A closed session hands nothing, as
    /// `Session::live` refuses it.
    #[cfg(all(feature = "threads", feature = "push"))]
    fn hand_push_held(
        &mut self,
        held: super::CoreGuard<'a, L, C, Abi>,
        record: &InPlaceRecord<'_, '_>,
    ) {
        #[cfg(test)]
        self.engine.takes.record_hands[RecordKind::Push as usize].fetch_add(1, Ordering::Relaxed);
        if self.engine.closed.load(Ordering::Acquire) {
            return;
        }
        self.engine
            .hand_lent_push_held(super::LiveCore::of(held), self.records.face, record);
        #[cfg(all(test, feature = "std", feature = "queryable"))]
        {
            *self.records.after_pushes = true;
        }
    }

    /// A Request whose body is a Put or a Del: handed to the subscribers its key
    /// reaches as the Push of that body is (`InPlaceRecord::lend_publication`), the session's lock
    /// let go of while they run as a Push's are. A session closed meanwhile hands them nothing.
    #[cfg(feature = "push")]
    // Out of line, as each kind's own arm: the Push it lends stays in this frame.
    #[inline(never)]
    fn publish_request(&mut self, record: &InPlaceRecord<'_, '_>) {
        let engine = self.engine;
        let face = self.records.face;
        record.lend_publication(|push| {
            if let Some(held) = self.take_session() {
                engine.hand_lent_push_held(held, face, push);
            }
        });
    }

    /// A Request, under `held`: its query read under the session's lock and handed to each
    /// queryable it reaches with the lock let go of, its Final owed after (`queries`). A Request no
    /// queryable is handed sends what its dispatch owes; one the lent
    /// form does not represent is handed by its owned projection.
    #[cfg(feature = "queryable")]
    // A part of the one body a Request is handed by (`Self::hand_asked`), so its queryables are
    // called on one frame of the two; out of line where a Request its reader kept is handed here
    // too.
    #[cfg_attr(wz_owes_answers, inline(never))]
    #[cfg_attr(not(wz_owes_answers), inline(always))]
    fn request(&mut self, mut held: LiveCore<'_, L, C, Abi>, record: &InPlaceRecord<'_, '_>) {
        let face = self.records.face;
        let mut room = wz_session_core::wireexpr_resolve::KeyexprBuf::new();
        let mut hand = held.0.hand();
        let mut arriving = super::queries::Arriving::of(self.engine, &self.records);
        let mut pinned = hand.pin_request(face, record, &mut room, &mut arriving);
        match &mut pinned {
            // SAFETY: what the query borrows outlives the walk, which holds it no longer than this
            // call: the frame is lent by the pump the read holds through it, `room` and `pinned`
            // stay in this frame, untouched, and the face's peer and its buffer are neither
            // written nor let go of while it runs (`queries`).
            Ok(Some(query)) => {
                let query = unsafe { super::past_the_lock(query, record) };
                self.engine.hand_query(held, &self.records, query);
            }
            // What it owes was told as it was read (`Arriving`).
            Ok(None) => {}
            Err(wz_session_core::driver_loop::OwedToProjection) => {
                if wz_session_core::driver_loop::OwedToProjection::BUILT {
                    self.engine
                        .hand_projected_query(held, &self.records, record);
                }
            }
        }
    }

    /// Dispatch a Declare into `core`, the state of the session its caller holds and lets go of
    /// after it (`Self::end_declare`), by the Declare's own entry (`Session::dispatch_declare`).
    /// `token` is the room a token's record is lent in, which no other is handed
    /// (`Self::declare_token`). A DeclFinal lends none, and the get it ended is handed out as the
    /// lock is let go of (`Session::end_held`).
    // Out of line where it has two callers, of which the one a token's record takes keeps a room.
    #[cfg_attr(feature = "liveliness", inline(never))]
    fn declare(
        &self,
        core: &mut EngineState<L, C, Abi>,
        declare: LentDeclare<'_, '_, '_>,
        #[cfg(feature = "liveliness")] token: Option<&mut super::registry::TokenRoom>,
    ) {
        self.begin_declare();
        self.engine.dispatch_declare(
            core,
            &self.records,
            declare,
            #[cfg(feature = "liveliness")]
            token,
        );
    }

    /// The Declare of a peer's token, under `held`: dispatched as any other (`Self::declare`) and
    /// lent in the room this keeps for it. An alive token answering a pending liveliness get is
    /// then handed to that get as a reply is (`replies`); any other token is handed to each
    /// liveliness subscriber it reaches once the lock is let go of (`tokens`). The hold of a token
    /// handed is let go of here; that of one that lent nothing stays in `held`, for its caller to
    /// end as every other Declare's (`Self::end_declare`).
    // Out of line: the room holds a key's whole text, which would stand on the stack under every
    // other declaration's chain of calls.
    #[cfg(feature = "liveliness")]
    #[inline(never)]
    fn declare_token(
        &mut self,
        held: &mut Option<LiveCore<'a, L, C, Abi>>,
        declare: LentDeclare<'_, '_, '_>,
    ) {
        use super::registry::{TokenLent, TokenRoom};
        let Some(core) = held else {
            return;
        };
        #[cfg(test)]
        self.engine
            .takes
            .token_rooms
            .fetch_add(1, Ordering::Relaxed);
        let mut room = TokenRoom::default();
        room.news.read_after(tables(&core.0.app).last_entity_id());
        self.declare(&mut core.0, declare, Some(&mut room));
        if matches!(room.lent, TokenLent::Nothing) {
            return;
        }
        let Some(held) = held.take() else {
            return;
        };
        #[cfg(feature = "threads")]
        self.tells_run(false);
        #[cfg(any(feature = "liveliness-get", feature = "liveliness-to-self"))]
        let face = self.records.face;
        match room.lent {
            #[cfg(feature = "liveliness-get")]
            TokenLent::Token { interest_id, get } => {
                let key = room.news.sample().keyexpr;
                self.engine.hand_token(held, face, (interest_id, get), key);
            }
            TokenLent::News => {
                // Read under the hold that bound the token or let go of it, so of two faces' news
                // on one key one alone is the first or the last.
                #[cfg(feature = "liveliness-to-self")]
                let holders = held.0.news_holders(&room.news, face.at());
                self.engine.hand_peer_token(
                    held,
                    &room.news,
                    #[cfg(feature = "liveliness-to-self")]
                    holders,
                    false,
                );
            }
            TokenLent::Nothing => {}
        }
    }
}

/// How many kinds of record there are (`RecordKind`): what the tests count the hands of each by.
#[cfg(test)]
pub(super) const RECORD_KINDS: usize = 7;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> EventSink
    for DirectSink<'_, L, C, Abi>
{
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        // A record is no event: every walk hands this sink one by `Self::record`.
        debug_assert!(
            !matches!(event, IterationEvent::InPlace(_)),
            "a lent record handed to the sink as an event"
        );
        // No plane reads one, and the program is called with nothing of it.
        if let Some(undecoded) = event.undecoded() {
            self.tell_undecoded(undecoded);
            return;
        }
        // A group's event is noted against the group under the lock its step is made under, and
        // dispatched with that lock let go of, as every record's dispatch takes it itself.
        #[cfg(all(feature = "group", feature = "threads"))]
        self.hold();
        #[cfg(feature = "group")]
        if let Some(group) = &self.group {
            group.notes.note(&event);
        }
        #[cfg(all(feature = "group", feature = "router"))]
        if let Some(group) = &mut self.group {
            match &event {
                IterationEvent::MulticastSource(member) => group.source = Some(*member),
                IterationEvent::MulticastPeerArrived(_) | IterationEvent::MulticastPeerLost(_) => {
                    group.moved |= group.routes
                }
                _ => {}
            }
        }
        #[cfg(wz_one_lock)]
        let link_held = self.link_held();
        #[cfg(all(feature = "group", feature = "threads", test))]
        let group_held = self.group_held();
        #[cfg(feature = "group")]
        let left = match &event {
            IterationEvent::MulticastPeerLost(lost) => Some(lost.sender),
            _ => None,
        };
        // Dispatched under the step's hold, which the dispatch lets go of before it calls out. One
        // no plane reads (`passed_over`) takes no session and calls nothing: the lock stays held
        // across it, so the member named ahead of each datagram's records costs no let-go and no
        // take again.
        self.hand(event);
        #[cfg(all(feature = "group", feature = "threads", test))]
        if group_held && self.held.is_none() {
            self.engine
                .takes
                .group_events_let_go
                .fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(feature = "group")]
        if let Some(sender) = left {
            self.retract_member(sender);
        }
        #[cfg(all(feature = "group", feature = "threads"))]
        self.hold();
        #[cfg(wz_one_lock)]
        if link_held {
            self.take_again();
        }
    }

    /// A link has one writer at a time: what the read sends on it (the KeepAlive, a Close, a step
    /// of the handshake) it sends under the face's place, as every send on the face is and as a
    /// close the place's holder carries out is, the session's lock let go of first (the place is
    /// taken before it). Where the faces share the session's send lock, that lock is taken before the
    /// place, as every send takes them, so an operation that holds the lock finds the place free
    /// (`found_held`): what the step does not wait for to the end waits in the lock's line as long
    /// as zenoh-pico's read waits on its socket before it turns to its other tasks, the send that
    /// holds the lock possibly waiting for room only this session's read makes where every send
    /// ends in its call, and the place, taken under it, is held by no send then. Elsewhere a send holds the place for its write and waits for room with nothing held
    /// (`Session::until_room`), so a step that waits for the place waits for one write, never for
    /// room; one that may not wait is not run while another holds the place. A place that holds
    /// no link's parts has no other writer, and the step runs. A group's row is written under its
    /// own place by the group's sends, which its step makes, so its step takes no face's place.
    #[cfg(wz_place_waits)]
    fn sends(&mut self, waits: bool, mut step: wz_session_core::thin_call::Step<'_>) -> bool {
        #[cfg(feature = "group")]
        let grouped = self.group.is_some();
        #[cfg(not(feature = "group"))]
        let grouped = false;
        #[cfg(not(all(wz_send_lock, wz_in_place)))]
        if grouped {
            step.call();
            return true;
        }
        self.let_go();
        #[cfg(wz_send_lock)]
        let _send = if waits {
            self.engine.send_held()
        } else {
            match self.engine.send_held_in_turn() {
                Some(send) => send,
                None => return false,
            }
        };
        #[cfg(all(wz_send_lock, wz_in_place))]
        if grouped {
            step.call();
            return true;
        }
        let site = &self.row.site;
        let held = if waits {
            site.hold_send().map_or(Lend::Empty, Lend::Lent)
        } else {
            site.try_hold_send()
        };
        if matches!(held, Lend::Held) {
            return false;
        }
        step.call();
        true
    }

    /// A group's step lets the session's lock go for each record it hands out and for each wait in
    /// the group's receive, and takes it again here alone, where its walk next reaches the members'
    /// table, their chains or the group's due: a datagram of one record takes it once. A link's
    /// walk reaches none of them.
    #[cfg(all(feature = "group", feature = "threads"))]
    fn hold(&mut self) {
        if self.group.is_some() {
            self.take_again();
        }
    }

    /// A group's member table grows a row past the most it grew to: the plane's queue of the
    /// changes held untold takes room for that row's two (`FacePlane::room_for`), of the heap as
    /// the row is, so a change of the member is never refused a seat. Where the heap refuses it,
    /// the JOIN is refused as the table's own row would be.
    #[cfg(all(feature = "group", feature = "connectivity"))]
    fn room_for_member(&self) -> bool {
        self.engine.faces.room_for(1)
    }

    // The one record walk of every face hands each record here, a link's and a group's member's
    // alike, by its kind. Inlined where the walk read it, whose body is one kind's, so each kind's
    // hand is compiled there alone and nothing on the way asks the record what it is.
    #[inline(always)]
    fn record(&mut self, record: InPlaceRecord<'_, '_>) {
        let kind = record.kind();
        // The hold the Declare before it left is a Declare's to take over: another kind's arm takes
        // the session as its own calls and send places need it. A step made under the lock hands
        // its hold to every kind.
        #[cfg(all(feature = "threads", not(wz_one_lock)))]
        if self.in_take && kind != RecordKind::Declare {
            self.let_go();
        }
        #[cfg(all(feature = "group", feature = "router"))]
        if let Some(group) = self.group.as_mut().filter(|_| kind == RecordKind::Declare) {
            group.moved |= group.routes;
        }
        #[cfg(all(feature = "group", feature = "router"))]
        if self.routes_group_record(&record) {
            return;
        }
        #[cfg(wz_one_lock)]
        let link_held = self.link_held();
        if !self.record_under_hold(kind, &record) {
            #[cfg(all(feature = "group", feature = "threads", test))]
            let group_held = self.group_held();
            // Dispatched under the step's hold, which the record's arm takes over and lets go of
            // before it calls out (`Self::take_session`): the session is taken once for the
            // record, not let go of and taken again around it.
            self.hand_record(kind, record);
            #[cfg(all(feature = "group", feature = "threads", test))]
            if group_held && self.held.is_none() {
                self.engine
                    .takes
                    .group_records_let_go
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
        #[cfg(wz_one_lock)]
        if link_held {
            self.take_again();
        }
    }

    // A record is judged where the session states ingress rules; a group's step hands its
    // members' records unjudged, as upstream governs no multicast transport, unless the session
    // governs its groups (`govern-multicast`).
    #[cfg(feature = "interceptors")]
    fn judges(&self) -> bool {
        #[cfg(feature = "group")]
        if self
            .group
            .as_ref()
            .is_some_and(|group| !group.notes.governed())
        {
            return false;
        }
        !self.engine.ingress.is_empty()
    }

    // Judged under the session's lock, which the face's key is read under: the hold the step is
    // made under where it has one, else a take of its own. Out of line: each kind's hand asks it,
    // and it is one for all of them.
    #[cfg(feature = "interceptors")]
    #[inline(never)]
    fn admit(
        &mut self,
        facts: &wz_session_core::judged::JudgedFacts<'_>,
    ) -> wz_session_core::driver_loop::Admission {
        // A group's hold, taken here where the record before let it go, is the record's hand's too.
        // It is taken before the peer is read, which lends the record's answer for the judgement.
        #[cfg(all(feature = "group", feature = "threads"))]
        if self.records.answer.ingress_peer().is_some() {
            self.hold();
        }
        let Some(peer) = self.records.answer.ingress_peer() else {
            return wz_session_core::driver_loop::Admission::Deliver;
        };
        let face = self.records.face;
        let rules = &self.engine.ingress;
        #[cfg(feature = "threads")]
        if let Some(held) = self.held.as_mut() {
            return super::ingress::admission(rules, &mut held.0, face, facts, peer);
        }
        match self.engine.live() {
            Some(mut held) => super::ingress::admission(rules, &mut held.0, face, facts, peer),
            // A closed session hands no record out.
            None => wz_session_core::driver_loop::Admission::Drop,
        }
    }

    // The planes read a query off what it asks (`queries`), so the queryables are called under none
    // of the view it was read by. A build with no queryable reads a publication's Request alone,
    // off its view.
    #[cfg(feature = "queryable")]
    fn takes_asks(&self) -> bool {
        true
    }

    #[cfg(feature = "queryable")]
    fn ask_place(&mut self) -> Option<&mut AskPlace> {
        self.asked.as_deref_mut()
    }

    // The place is out of the sink while its Request is handed, for the record borrows it.
    // Out of line: the one body a Request is handed by, whichever walk or read asks for it.
    #[cfg(feature = "queryable")]
    #[inline(never)]
    fn hand_asked(&mut self) {
        if let Some(asked) = self.asked.take() {
            asked.hand(self);
            self.asked = Some(asked);
        }
    }

    // No plane reads a fragment, and the chain it completes is handed out as records. Handed to
    // the face's tables, it would count as a write of them and owe the session's bookkeeping at
    // the face's next look, for every fragment of a stream of long messages.
    fn fragment(&mut self, _fragment: wz_session_core::driver_loop::InPlaceFragment<'_>) {}

    /// A closed session takes no record past the one whose callback closed it. A link that owes
    /// answers it had no room for is read on, its Requests kept (`Self::keep_request`), until they
    /// take a batch or the Final of one refused waits (`Session::reads_stop_for_room`): the next
    /// record stays in the stream.
    // Where the build joins groups, whose walk is the links' walk of this hand, the closed word
    // stops either face's walk at the next record. A build of links alone that keeps no Final in
    // its rows asks nothing: its walk then has no stop at all, the records after a close refused
    // one by one (`Session::live`) and the datagram let go with the closed session's link.
    #[cfg(any(feature = "group", feature = "queryable", feature = "interest-answer"))]
    fn takes_another(&mut self) -> bool {
        if self.engine.closed.load(Ordering::Acquire) {
            return false;
        }
        // An Interest read while an answer is owed is kept owed in the rows of the peer's side,
        // so the read goes on past it, until those rows could keep no other.
        #[cfg(feature = "interest-answer")]
        if self.records.owed_answer.stops() {
            return false;
        }
        #[cfg(wz_owes_answers)]
        {
            !self.stops_for_room()
        }
        #[cfg(not(wz_owes_answers))]
        {
            true
        }
    }

    /// A Request of a link that owes answers stays where it lies in a session that keeps none: the
    /// debt may have been made by another thread while the reader waited for the record, after the
    /// read asked whether it goes on (docs/design/reader-stops-for-room.md, section 5).
    #[cfg(wz_owes_answers)]
    fn leaves_request(&mut self) -> bool {
        self.owes_unkept()
    }

    /// The last fragment of a Request too long for the store stays in the stream while the link owes
    /// answers or Requests read before it are kept, so it is handed in its turn and whole: refused,
    /// its Final alone would tell its requester that nothing answers. The read stops at it
    /// (`Session::reads_stop_for_room`), as zenoh's waits in the send of the answer before it
    /// (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `callback.handle_message(msg)`).
    #[cfg(wz_owes_answers)]
    fn leaves_long_request(&mut self, wire: usize) -> bool {
        if !super::parked::too_long(wire) {
            return false;
        }
        let owes = &self.row.words.owes;
        let leaves = self.owes_room() || owes.word().keeps_requests();
        owes.tell_long(leaves);
        leaves
    }

    // Handed to the session's queryables as its read would have handed it, and to nothing else of
    // a record's arm: its key's note, its judging and its keeping were done as it was first read.
    #[cfg(wz_owes_answers)]
    fn kept_request(&mut self, record: InPlaceRecord<'_, '_>) {
        if let Some(held) = self.engine.live() {
            self.request(held, &record);
        }
    }

    // Where every send ends in its call no answer is owed, so no Request is kept for its dispatch.
    #[inline(always)]
    fn keeps_requests(&self) -> bool {
        cfg!(wz_owes_answers)
    }

    // A group's frame ends as a link's does: a member's answer was written as its record was
    // handed, under the row's send place, so the end owes nothing the step's lock keeps out but
    // the answers its frame put off (`Self::answer_put_off`).
    fn end_records(&mut self) {
        #[cfg(any(feature = "interest-answer", feature = "group"))]
        if super::replay::ANSWER_ONCE_ALLOWED {
            self.answer_put_off();
        }
        // A walk that left a Query ends at it, so what ended the run of Pushes before it is a
        // record of their frame.
        #[cfg(all(test, feature = "std", feature = "queryable"))]
        {
            let left = self.asked.as_ref().is_some_and(|place| place.holds());
            self.end_push_run(left);
        }
        #[cfg(wz_push_runs)]
        {
            self.keeps_next = true;
        }
    }

    // A link's read hands the Pushes it knows by their bytes as a run (`repeats`).
    #[cfg(wz_push_runs)]
    #[inline(never)]
    fn walk_lent(
        &mut self,
        walk: &mut wz_session_core::driver_loop::LentWalk<'_>,
    ) -> Result<(usize, bool), wz_session_core::parse_error::InboundParseError> {
        wz_session_core::driver_loop::walk_lent_repeats(walk, self)
    }

    /// A run of a link's units ends once a callback closed the session, and once the link had no
    /// room for the rest of an Interest's answer, which goes before what is read next. One that left the link
    /// owing answers it had no room for does not end it in a session of streams: the read goes on,
    /// so the peer's stream drains and the peer finds room for what it owes in turn
    /// (`Self::keep_request`). In a session that keeps no Request it does, for the datagram a
    /// Request was left in would be read again at once (`Self::leaves_request`).
    fn reads_on(&self) -> bool {
        // The next unit's first record is asked nothing (`Self::takes_another`), and an Interest
        // there could not be kept owed where the rows of the peer's side are full.
        #[cfg(feature = "interest-answer")]
        if self.records.owed_answer.stops() {
            return false;
        }
        // Nor is a Request there asked whether the read stops for room: a link whose read stops
        // takes no next unit (`Session::reads_stop_for_room`).
        #[cfg(wz_owes_answers)]
        if self.owes_unkept() || self.stops_for_room() || self.row.words.owes.word().leaves_long() {
            return false;
        }
        !self.engine.closed.load(Ordering::Acquire)
    }

    // The wait reaches the group's receive half alone, which no face shares: the session's lock
    // the step is made under is let go of for it, as for a record handed out, so no other thread's
    // put or declaration waits behind a quiet group. The walk of the datagram the wait kept takes
    // it again (`EventSink::hold`).
    #[cfg(feature = "group")]
    fn waits(&mut self) {
        #[cfg(feature = "threads")]
        self.let_go();
        #[cfg(test)]
        self.engine
            .takes
            .group_run_waits
            .fetch_add(1, Ordering::Relaxed);
    }

    #[cfg(feature = "group")]
    fn owes_turn(&mut self, now_us: u64) -> bool {
        self.engine.read_owed(now_us)
    }

    // A step made under the lock keeps its hold past the take. Without threads no other thread
    // reaches the session, so the step takes no lock (`Self::held` is not there) and a take of units
    // has no hold to keep between its records or to let go of at its end.
    fn takes_units(&mut self, begun: bool) {
        #[cfg(feature = "threads")]
        {
            self.in_take = begun;
            if !begun {
                #[cfg(not(wz_one_lock))]
                self.let_go();
                // What the step does under the hold from here is no run of declarations, and the
                // step's end lets go of it without telling (`Self::take_held`).
                #[cfg(wz_one_lock)]
                if self.held.is_some() {
                    self.tells_run(false);
                }
            }
        }
        #[cfg(not(feature = "threads"))]
        let _ = begun;
    }
}

#[cfg(wz_push_runs)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> RepeatSink
    for DirectSink<'_, L, C, Abi>
{
    // Out of line: the hand's room is gone before the walk of any other record is entered.
    #[inline(never)]
    fn take_repeats(
        &mut self,
        rest: &[u8],
        reliable: bool,
        priority: wz_session_core::qos::Priority,
    ) -> usize {
        if !self.records.repeats.holds() || !self.reads_repeats() {
            return 0;
        }
        // No link stands joined to the face as the run begins, and one that joins moves this count.
        #[cfg(wz_face_joins)]
        if !self.one_link() {
            return 0;
        }
        let engine = self.engine;
        #[cfg(wz_face_joins)]
        let at = self.records.face.at();
        #[cfg(wz_face_joins)]
        let link_joined = {
            let joins = self.records.repeats.joins();
            move || {
                engine
                    .direct
                    .get(at)
                    .is_some_and(|row| row.words.joins.load(Ordering::Acquire) != joins)
            }
        };
        #[cfg(not(wz_face_joins))]
        let link_joined = || false;
        let read = engine.hand_repeats(
            self.records.repeats,
            rest,
            (self.records.face, reliable, priority),
            link_joined,
        );
        #[cfg(all(test, feature = "std", feature = "queryable"))]
        if read != 0 {
            *self.records.after_pushes = true;
        }
        read
    }

    fn asks_repeats(&mut self) -> bool {
        #[cfg(wz_face_joins)]
        if !self.one_link() {
            return false;
        }
        self.keeps_next && self.reads_repeats()
    }

    fn read_alone(
        &mut self,
        wire: &[u8],
        reliable: bool,
        priority: wz_session_core::qos::Priority,
    ) {
        self.keeps_next = false;
        self.records.repeats.learn(wire, reliable, priority);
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
    type PlaceLock = crate::form::OneHolderPlace;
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
// (`UnderFaceLocks`); a form with none steps each link under the session's lock (`wz_one_lock`).
#[cfg(all(feature = "threads", not(wz_one_lock)))]
const _: fn(
    PhantomData<crate::form::FormLock>,
) -> PhantomData<wz_runtime_coop::sync::Confined<crate::form::UnderFaceLocks>> =
    core::convert::identity;

/// The link of a face while it is up or in its handshake, as the session reads it: a view of what
/// the session's record keeps of the link ([`DirectPlaced`]), which reaches the face's place, the
/// link's parts in it, through its handle on the face's row; made for each read.
pub(super) type DirectWire<'w, L, C, Abi> = SiteWire<'w, DirectFace<L, C, Abi>>;

/// What the session's record of a face keeps of the link placed in the face's row: a handle on the
/// row, the waits the session owns and what the link counts (`Session::place_link_session`).
pub(super) type DirectPlaced<L, C, Abi> = PlacedLink<DirectFace<L, C, Abi>>;

/// The place of the one link's send part.
type DirectSite<L, C, Abi> = FaceSite<DirectLock, DirectParts<L, C, Abi>>;

/// A hold of a face's send place ([`DirectSite`]), its send part reached through it. Named where a
/// hold is kept past the call that took it: a hold the program keeps, the dial role's alone, a
/// group's row's, and the place one leg of a publish is sent under.
#[cfg(any(
    wz_transmit_hold,
    wz_face_writes,
    feature = "group",
    not(any(feature = "listen", wz_send_lock))
))]
type DirectSend<'a, L, C, Abi> = SiteSend<'a, DirectLock, DirectParts<L, C, Abi>>;

/// What a hold of faces' send places reaches through [`FaceTx`] where each face keeps its own
/// place: a publish's leg that holds one face's place alone, the take that decides a publish or an
/// operation's plan, which holds none, or, on one thread, an operation that tries each face's
/// place as it sends to that face.
#[cfg(wz_face_places)]
enum Held<'a, C: ClockSource + 'static, D: ?Sized + DynSink> {
    /// An operation where the build writes no plan (`Session::live_on_link`): the session's
    /// lock alone, each send lent its face's link by a try of that face's place, one face at a
    /// time. On the one thread of the form no other holder has a face's place while this one holds
    /// the session, so the try finds the place free and no place is held across faces. A send to
    /// a group lends its row's place the same way (`group::GroupFace::tell_now`).
    #[cfg(not(wz_plans))]
    Each,
    /// A publish's leg on the face at place `at` alone, named by its word, which its link's end
    /// shares with the read, and that face's link's session while its place holds one.
    Alone {
        #[cfg(feature = "push")]
        at: usize,
        /// What the read of the face owes its link is read off it too, rather than found by the
        /// face's place again (`FaceTx::owes_first`).
        face: &'a owed::OwesMark,
        wire: Option<&'a LinkSession<C, D>>,
    },
    /// A take of the session that holds no face's place: the one that decides a publish and reads
    /// which faces its legs go to (`Session::put_on_faces`), before any face's place is held,
    /// and an operation's decision into a plan, whose legs are written after it
    /// (`Session::begin_plan`).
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

/// A hold of a face's send place the program keeps across its calls (`Session::keep_transmit`),
/// with the thread that took it: the place's hold is a lock of that thread, let go of by it alone.
#[cfg(wz_transmit_hold)]
pub(super) struct TransmitKept<
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
> {
    /// The word of the thread that keeps the hold (`os::current_word`), `0` while none is kept.
    by: crate::atomic::AtomicUsize,
    /// The hold, reached only by the thread whose word `by` holds.
    send: core::cell::UnsafeCell<Option<DirectSend<'static, L, C, Abi>>>,
}

// SAFETY: `send` is written and emptied only by the thread whose word `by` holds, from its take
// of the place to its let go of it (`Session::keep_transmit`, `Session::let_go_transmit`),
// so no two threads reach it at once; a drop on any other thread forgets the hold rather than let
// go of a lock it does not hold. Every other thread reads `by` alone, an atomic.
#[cfg(wz_transmit_hold)]
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Send
    for TransmitKept<L, C, Abi>
{
}
// SAFETY: as `Send`.
#[cfg(wz_transmit_hold)]
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Sync
    for TransmitKept<L, C, Abi>
{
}

#[cfg(wz_transmit_hold)]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    TransmitKept<L, C, Abi>
{
    /// No hold kept.
    fn new() -> Self {
        Self {
            by: crate::atomic::AtomicUsize::new(0),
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
    /// and `me` is the calling thread's word.
    unsafe fn try_keep(&self, site: &DirectSite<L, C, Abi>, me: usize) -> Lend<()> {
        let send = match site.try_hold_send() {
            Lend::Lent(send) => ManuallyDrop::new(send),
            Lend::Empty => return Lend::Empty,
            Lend::Held => return Lend::Held,
        };
        let at: *const DirectSend<'_, L, C, Abi> = &*send;
        // SAFETY: read once out of a value that is not dropped. The hold borrows `site`, which lies
        // where it is for as long as the face does, and the row's drop lets go of this before
        // `site` (`FaceRec::drop_row`): the lifetime it is kept under is not relied on past that.
        let send = unsafe { at.cast::<DirectSend<'static, L, C, Abi>>().read() };
        // SAFETY: this thread holds the place, so no hold is kept here by another, and none by this
        // thread either: its hold of every face is taken once (`Session::keep_transmit`).
        unsafe { *self.send.get() = Some(send) };
        self.by.store(me, Ordering::Release);
        Lend::Lent(())
    }

    /// Whether the thread whose word is `me` keeps the hold here.
    #[cfg(wz_put_marks)]
    fn kept_by(&self, me: usize) -> bool {
        self.by.load(Ordering::Acquire) == me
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
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Drop
    for TransmitKept<L, C, Abi>
{
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(wz_transmit_hold)]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    TransmitKept<L, C, Abi>
{
    /// Let go of the hold kept here as the row goes, whichever thread drops the row: what the
    /// row's drop does before its send place goes (`FaceRec::drop_row`), and the drop again, which
    /// then finds none.
    pub(super) fn release(&mut self) {
        let by = *self.by.get_mut();
        if by == 0 {
            return;
        }
        *self.by.get_mut() = 0;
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

/// What an operation holds of the faces' send places, taken before the session's lock
/// (`Session::live_on_link`, `Session::on_face_legs`, `Session::on_faces`): a send
/// to a held face writes the wire its hold holds; a send to any other face is lent that face's
/// link by a try of its place, which waits for nothing under the session's lock
/// (`super::send_through`). A build that takes no face beside the dial role's holds that face's
/// place alone, and every face's record names that face, so what it holds is the face's wire: no
/// walk finds it and no try reaches past it. An operation of a build of one thread holds no
/// face's, whether the faces share one send place, the session's lock (`wz_one_send_place`), or
/// each keeps its own (`Held::Each`): every send is lent its face's link by a try of the face's
/// place, which no other holder has while the one thread holds the session.
pub(super) struct FaceTx<'a, C: ClockSource + 'static, D: ?Sized + DynSink> {
    /// The faces whose places the hold holds.
    #[cfg(wz_face_places)]
    held: Held<'a, C, D>,
    /// The dial role's wire while its place holds one; a place that holds none is not held, and
    /// a try of it would find no link either.
    #[cfg(wz_dial_wire)]
    wire: Option<&'a LinkSession<C, D>>,
    /// No face's wire: the hold is the session's lock alone, which reaches every face.
    #[cfg(not(any(wz_face_places, wz_dial_wire)))]
    every: PhantomData<&'a LinkSession<C, D>>,
}

/// The faces' legs of the plans, a column of the face table `rows`, a row's own.
#[cfg(wz_plans)]
fn legs_of<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    rows: &DirectRows<L, C, Abi>,
) -> plan::LegsOf<'_, '_> {
    plan::LegsOf::over(rows, |rows, at| {
        rows.get(at)
            .map(|face| (&face.words.legs, face.words.gate.link()))
    })
}

/// An operation deciding into a plan (`Session::begin_plan`): the slot it took and what it
/// holds across its decision.
#[cfg(wz_plans)]
struct Planning<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
{
    engine: &'a Session<L, C, Abi>,
    slot: PlanSlot<'a>,
    held: PlanHeld<'a, L, C, Abi>,
}

#[cfg(wz_plans)]
impl<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Planning<'a, L, C, Abi>
{
    /// The session's state and the legs the decision tells the faces through.
    fn parts(&mut self) -> (&mut EngineState<L, C, Abi>, Legs<'_, C, L, Abi>) {
        let Self { engine, slot, held } = self;
        let (core, tx) = held.parts();
        (
            core,
            Legs::planned(tx, Draft::new(slot, legs_of(&engine.direct))),
        )
    }
}

/// What a decision into a plan holds (`Session::begin_plan`): the session's state alone, and
/// no row's send place, so a send that is no leg of the plan reaches a face by a try of its place.
#[cfg(wz_plans)]
struct PlanHeld<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    LiveCore<'a, L, C, Abi>,
);

#[cfg(wz_plans)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    PlanHeld<'_, L, C, Abi>
{
    /// The session's state, and the hold of no face's place.
    fn parts(&mut self) -> (&mut EngineState<L, C, Abi>, LinkTxOf<'_, C, L>) {
        #[cfg(wz_face_places)]
        let tx = FaceTx::deciding();
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let tx = FaceTx { wire: None };
        (&mut self.0 .0, tx)
    }
}

/// One pass of a plan's write (`Session::write_plan`), as every send that may not be dropped
/// passes (`Session::until_room`): what it asks each face's link and where it stands in the
/// faces' lines.
#[cfg(wz_plans)]
#[derive(Clone, Copy)]
struct PlanPass<'a> {
    /// Whether the plan's wait for room is spent.
    spent: bool,
    /// What the passes before it found, its places in the faces' lines among it; `None` on the
    /// first.
    again: Option<&'a Again>,
}

#[cfg(wz_plans)]
impl PlanPass<'_> {
    /// How the pass asks a link for room: once and with no wait, the wait spent or not.
    const fn room_ask(self) -> RoomAsk {
        if self.spent {
            RoomAsk::Spent
        } else {
            RoomAsk::Tries
        }
    }
}

/// The one leg of an answer to a query (`Session::write_at_query_place`): the row at place `at`
/// it goes to, and the generation of that row's link the decision found, the bits a plan's leg
/// keeps (`plan::Leg::is_on`).
#[cfg(all(wz_plans, feature = "queryable"))]
#[derive(Clone, Copy)]
pub(super) struct AnswerLeg {
    at: usize,
    link: u16,
}

/// The legs a write writes under the faces' send places (`Session::write_plan`): those of the
/// plan in a slot, or the one leg of an answer decided with no plan, its sends named `sender`
/// (`Session::answer_after_take`).
#[cfg(wz_plans)]
#[derive(Clone, Copy)]
enum PlanWrite<'s, 'p> {
    Plan(&'s PlanSlot<'p>),
    #[cfg(feature = "queryable")]
    Answer {
        leg: AnswerLeg,
        sender: u64,
    },
}

#[cfg(wz_plans)]
impl<'s, 'p> PlanWrite<'s, 'p> {
    /// The plan's slot, where the legs are a plan's.
    fn slot(self) -> Option<&'s PlanSlot<'p>> {
        match self {
            Self::Plan(slot) => Some(slot),
            #[cfg(feature = "queryable")]
            Self::Answer { .. } => None,
        }
    }
}

/// What a pass over a plan's faces left to write (`Session::write_pass`).
#[cfg(wz_plans)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LegsLeft {
    /// Every leg is written.
    None,
    /// A leg at its turn whose face's send place another sender holds, at this place, the first.
    Held(usize),
    /// Legs whose faces' links had no room for them, and none held.
    NoRoom,
    /// Legs whose faces are not at their turn, and none held or without room.
    NotAtTurn,
}

/// What a write of a plan's leg to a face by a try of its send place came to
/// (`Session::write_leg`).
#[cfg(wz_plans)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LegWrite {
    /// Written, the face's turn passed on.
    Written,
    /// Another sender holds the face's send place.
    Held,
    /// The face's link had no room for an entry: the rest of the leg keeps the face's turn.
    NoRoom,
}

#[cfg(wz_plans)]
impl LegWrite {
    /// A write under the face's place that `stopped` for want of room, or wrote the leg whole.
    fn of(stopped: bool) -> Self {
        if stopped {
            return Self::NoRoom;
        }
        Self::Written
    }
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

/// Write the link whose actions are `actions` the entries `entries` of a plan's leg to it, each
/// of which is the operation's own message, `own`: whether the link refused one, and the entries
/// left for want of room. Where the session asks its link for room once and a send found none
/// (`RoomAsk::Tries`), the write stops at that entry, which is unsent, and it and every later one
/// are left for the writer to write again once the link has room.
#[cfg(wz_plans)]
fn write_entries<C: ClockSource + 'static, D: ?Sized + DynSink>(
    entries: u16,
    actions: &LinkActions<C, D>,
    own: Option<&dyn SendTo<C, D>>,
) -> (bool, u16) {
    let mut refused = false;
    let mut left = entries;
    // A refusal before this write was another send's, which its owner read or never will.
    let _ = actions.take_room_refused();
    while left != 0 {
        let took = own.is_none_or(|own| own.send_to(actions));
        if actions.take_room_refused() {
            break;
        }
        refused |= !took;
        // The lowest entry left is the one sent.
        left &= left.wrapping_sub(1);
    }
    (refused, left)
}

/// Send the Final of `rid`, of `qos`, over `actions` on the share of the link's room kept for what
/// the session itself must send (`SessionLinkActions::set_link_reserve`), asking as `ask` says:
/// once with no wait (`RoomAsk::Tries`), or past the wait its sender spent
/// (`RoomAsk::Spent`, settled by the session's expiry policy where there is still no room); under
/// the face's send place the caller holds: whether the link took it.
/// The share is one slot, which a Final shares with the frames of the link's own life (its
/// handshake, its keep-alive, its close) and with no data: each of those is one small frame its
/// sender sends again or does without when the share is taken, a Final from its row
/// (`FinalHolds::owed_at`), so the slot is free again once the stream took the one frame in
/// it. A reply in the share could hold it with its query's Final behind it.
#[cfg(wz_owes_answers)]
pub(super) fn send_final_reserved<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    rid: wz_session_core::wire_id::RequestId,
    qos: wz_session_core::sample::QosLevel,
    ask: RoomAsk,
) -> bool {
    let ask = actions.set_room_ask(ask);
    let reserve = actions.set_link_reserve(true);
    // A refusal before this send was another send's, which its owner read or never will.
    let _ = actions.take_room_refused();
    actions.send_response_final(rid, qos);
    let took = !actions.take_room_refused();
    actions.set_link_reserve(reserve);
    actions.set_room_ask(ask);
    took
}

/// Send a reply held for its link's room as it was written, `written` and its `bytes`, over
/// `actions`, asking as `ask` says. Under the face's send place the caller holds.
#[cfg(wz_owes_answers)]
fn send_owed<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
    written: &wz_session_core::session_actions::WrittenReply,
    bytes: &[u8],
    ask: RoomAsk,
) -> super::owed::Sent {
    let before = actions.set_room_ask(ask);
    // A refusal before this send was another send's, which its owner read or never will.
    let _ = actions.take_room_refused();
    let sent = actions.send_written_reply(written, bytes);
    let took = !actions.take_room_refused();
    actions.set_room_ask(before);
    match sent {
        Err(_) if took => super::owed::Sent::Lost,
        _ => sent_of(took),
    }
}

/// What a send of an owed answer came to, by whether its link `took` it.
#[cfg(wz_owes_answers)]
fn sent_of(took: bool) -> super::owed::Sent {
    if took {
        super::owed::Sent::Took
    } else {
        super::owed::Sent::NoRoom
    }
}

/// The place the take that decides a publish holds (`FaceTx::deciding`): no row's, so behind a
/// send on any row, a group's among them, the take tries the session again once that send is
/// done (`Holder::room` answering it `Room::Free`) and is dropped on no face, and no face is asked
/// for its room on its behalf; the publish meets each row's own place after the take, where it is
/// dropped on that row alone if at all. Past every face's place, and below the marks of the
/// holders that send on no face.
#[cfg(all(feature = "push", wz_face_places))]
pub(super) const DECIDING: usize = usize::MAX - 4;

/// The word a link's session keeps its due in, as the session's lock kind makes it; a group's
/// session keeps its own due in its row's word of the same kind, and a face's gate on its link the
/// link's generation (`FaceGate`).
pub(super) type LinkWord = <SessionLock as wz_runtime_coop::sync::LockKind>::Word;

/// A face row's gate on its link (`DirectFace::gate`): every send of the link's session resolves
/// the link through it, and the read retires it before the link goes (`DirectFace::drop_pump`), so
/// a send that holds the face's place across the link's loss finds no link and answers that its
/// writer went. It lies in the face's row, which is built once for the session
/// (`DirectFace::init_at`) and goes with it, so no place on the gate outlives it.
pub(super) struct FaceGate(RowGate<LinkWord>);

// SAFETY: an atomic word is written and read from any thread. A cell word is the form's of one
// thread (no `threads`), whose every reader and writer of it is that thread.
unsafe impl Sync for FaceGate {}

#[cfg(any(wz_plans, wz_owes_answers))]
impl FaceGate {
    /// The generation of the face's link, the low bits a plan's leg keeps (`plan::Leg::is_on`)
    /// and a Request kept while its link owed answers is held by: the face's one count of its
    /// links, which moves as the read retires a link and as the next is placed.
    fn link(&self) -> u16 {
        self.0.generation() as u16
    }
}

/// The face's link in the row's place, with the face's gate on it, which the parts' hold of the
/// row keeps until no send holds the link (`PlacedActions`), its drop retiring the face's gate
/// before the link goes.
type LinkCellOf<L> = RowLink<<L as SessionLinks<LinkCount>>::Body, LinkCount, LinkWord>;

/// A face row's due word (`DirectFace::due_word`): the session lock kind's word, owned by the row
/// and lent to each link the row holds (`wz_session_core::due_word`), so the face table holds the
/// one due of each link in every form.
#[cfg(any(feature = "listen", feature = "group"))]
pub(super) struct RowWord(LinkWord);

// SAFETY: an atomic word is written and read from any thread: a link writes it under the
// session's lock, and a read working out its wait loads it with nothing held. A cell word is the
// form's of one thread (no `threads`), whose every reader and writer of it is that thread.
#[cfg(any(feature = "listen", feature = "group"))]
unsafe impl Sync for RowWord {}

/// The session's own due beside its lock (`Session::lock`), where the session takes faces past the
/// dial role's: one word as a face row's due is (`RowWord`), in microseconds from the
/// session's epoch, in the one form of a due (`wz_session_core::due_word`). Every hold of the lock
/// writes it as it lets go (`Timing::quiet_due_us`), and a pass reads it, with nothing of the
/// session held (`Session::seat_wait`, `Session::end_pass`), as zenoh-pico's read task reads
/// its peers with no look at its session's own timers.
#[cfg(any(feature = "listen", feature = "group"))]
pub(super) struct SessionDue<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
{
    word: RowWord,
    /// How many faces stood (`FacesStanding`) as the last hold that moved a link let go, so a
    /// step's report counts its links with no hold.
    links: crate::atomic::AtomicU16,
    /// The config's bound of a read's wait for input (`CoopConfig::idle_wait_ms`): what a wait
    /// whose session's entries are kept from the one before is bounded by (`Session::seat_wait`),
    /// and an owner's. Beside `links`, in room the due's alignment leaves.
    idle_wait_ms: u32,
    /// A clone of the session's clock, which shares its source.
    clock: C,
    /// How often a read read the clock here ([`Self::now_us`]), which the tests count.
    #[cfg(test)]
    clock_reads: crate::atomic::AtomicUsize,
    /// What a hold writes as it lets go, bound by the open, whose bounds of the session's types
    /// the reading needs and a hold's drop does not have.
    due_of: fn(&EngineState<L, C, Abi>) -> u64,
}

#[cfg(any(feature = "listen", feature = "group"))]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> SessionDue<L, C, Abi> {
    /// The due of a session no hold has let go of yet: to be looked at at once. `idle_wait_ms`:
    /// the config's bound of a read's wait for input.
    pub(super) fn new(
        clock: C,
        idle_wait_ms: u32,
        due_of: fn(&EngineState<L, C, Abi>) -> u64,
    ) -> Self {
        Self {
            word: RowWord(<LinkWord as wz_session_core::runtime_cell::WordCell>::new(
                wz_session_core::due_word::DUE_READ_ANEW,
            )),
            links: crate::atomic::AtomicU16::new(0),
            idle_wait_ms,
            clock,
            #[cfg(test)]
            clock_reads: crate::atomic::AtomicUsize::new(0),
            due_of,
        }
    }

    /// The config's bound of a read's wait for input, in microseconds.
    #[inline(always)]
    fn idle_wait_us(&self) -> u64 {
        u64::from(self.idle_wait_ms).saturating_mul(1_000)
    }

    /// The session's clock, in microseconds, read with nothing of the session held.
    #[inline(always)]
    fn now_us(&self) -> u64 {
        #[cfg(test)]
        self.clock_reads.fetch_add(1, Ordering::Relaxed);
        self.clock.now_us()
    }

    /// How often a read read the clock here since the open ([`Self::now_us`]).
    #[cfg(all(test, feature = "std"))]
    pub(super) fn clock_reads(&self) -> usize {
        self.clock_reads.load(Ordering::Relaxed)
    }

    /// Write the due and the links up `core` leaves, under the hold that lets it go.
    #[inline]
    pub(super) fn leave(&self, core: &EngineState<L, C, Abi>) {
        #[cfg(test)]
        core.engine
            .due_readings
            .set(core.engine.due_readings.get() + 1);
        wz_session_core::due_word::hold_own(&self.word.0, (self.due_of)(core));
        self.links
            .store(core.engine.standing.count() as u16, Ordering::Release);
    }

    /// Whether the word and the links up hold what a hold that lets `core` go would write now
    /// ([`Self::leave`]): what a let-go that writes nothing must leave, which the tests check.
    #[cfg(all(test, feature = "std"))]
    pub(super) fn holds_left_by(&self, core: &EngineState<L, C, Abi>) -> bool {
        use core::sync::atomic::Ordering;
        use wz_session_core::runtime_cell::WordCell;
        let left = <LinkWord as WordCell>::new(0);
        wz_session_core::due_word::hold_own(&left, (self.due_of)(core));
        WordCell::load(&left, Ordering::Relaxed) == WordCell::load(&self.word.0, Ordering::Acquire)
            && usize::from(self.links.load(Ordering::Acquire)) == core.engine.standing.count()
    }

    /// When a wait is to end for the session's own due, in microseconds from the session's epoch
    /// (`wz_session_core::due_word::wait_due_ms`, which reads a word in its holder's unit): `0`
    /// at once, `NO_DUE` never.
    #[inline]
    fn due_word_us(&self) -> u64 {
        wz_session_core::due_word::wait_due_ms(&self.word.0)
    }

    /// When the session next owes a look of its own, on its clock in microseconds, the word's
    /// microseconds counted from `epoch_us`: `None` where it owes one now, `u64::MAX` for never.
    #[inline]
    fn due_us(&self, epoch_us: u64) -> Option<u64> {
        match self.due_word_us() {
            0 => None,
            due_us => Some(epoch_us.saturating_add(due_us)),
        }
    }
}

/// The bound a driven read's driver is handed where the read gathers no wait of its own (another
/// read holds the seat, or a group's receive is what it would wait in): a look, at most `most_us`,
/// in the program's milliseconds.
#[cfg(feature = "driven-reader")]
fn driven_look_ms(most_us: u64) -> u32 {
    wz_runtime_coop::session_drive::wait_ms(most_us.min(wz_runtime_coop::session_drive::LOOK_US))
}

/// What a row's read column holds, in one place: a link's pump in a face's row, the group's handles
/// in a group's (`group-face.md` 5.3), never both, so a face row is as large as the larger alone.
#[repr(C)]
union Column<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    link: ManuallyDrop<DirectRecord<L, C, Abi>>,
    #[cfg(feature = "group")]
    group: ManuallyDrop<super::group::GroupPump<SinkOf<L>, C, GroupOf<L>, Abi>>,
}

/// The receive of a face's link as the face's row holds it, under the face's read slot: the pump,
/// written in its place as the link is placed (`Session::place_link_session`), and, where a
/// link's fragments rejoin in a Router (`reassembly-router`, its policy on), the face's Router,
/// which a group's session of the row stages its members' chains in too. The Router is lent
/// to the pump's receive for each unit it takes through the row's own cell, which the pump was
/// handed at its placing and no other face's pump looks in, so a read that steps this face's pump
/// on one thread and a read that steps another face's on another each find their own face's
/// Router. Without one, the pump's receive rejoins them in buffers of its own, one for each
/// reliability, written with it, and a group's members in theirs in the group's row: no Router,
/// nothing lent. Walked by the face's read (`FaceRead`) only while the
/// records beside it are held, exactly while the pump is written (`pump_of`).
pub(super) struct LinkRx<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// The face's Router where the session's policy rejoins in Routers, `None` where the link's
    /// own buffers rejoin its messages.
    #[cfg(feature = "reassembly-router")]
    router: Option<SessionReassembly>,
    #[cfg(feature = "reassembly-router")]
    lend: LendCell<SessionReassembly>,
    /// The handle on `lend` the pump was handed at its placing, which the lend reaches the cell
    /// through too: the pump's receive writes the cell through this handle, so a lend through any
    /// other path to the cell (one made from the row's `&mut`) would not outlive the receive's
    /// first write. `None` until a pump is placed, and written whenever a pump is.
    #[cfg(feature = "reassembly-router")]
    place: Option<RouterPlace>,
    /// The face's gate's handle on the link the pump steps, written as the pump is placed
    /// (`Session::place_link_session`) and retired before it goes (`drop_receive`):
    /// `None` while no link of the gate's is placed.
    placed: Option<RowPlace<SinkOf<L>, LinkWord>>,
    /// The row's read column: the link's pump, written as its link is placed and dropped by the
    /// holder of the row's read slot (`drop_receive`), the records beside it held exactly while it
    /// is written; or the session of the group whose place the row is, written by the group's
    /// first join, which is given the row here (`Self::group_column`), and gone with the group's
    /// leave or the receive, as `grouped` says. Last, so a group's handles go after the Router
    /// its leave ends the members' chains in.
    held: MaybeUninit<Column<L, C, Abi>>,
    /// Whether the group's handles are written.
    #[cfg(feature = "group")]
    grouped: bool,
}

// A link's pump is dropped by the holder of the row's read slot, never by the receive; the group's
// handles go with the receive where no leave took them, after the Router.
#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Drop
    for LinkRx<L, C, Abi>
{
    fn drop(&mut self) {
        #[cfg(feature = "reassembly-router")]
        drop(self.router.take());
        drop(self.take_group());
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> LinkRx<L, C, Abi> {
    /// The receive of a row whose Router is `router` where it holds one, no pump written, nothing
    /// lent, written at `at` with the column's room left as it lies.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped.
    unsafe fn write_at(
        at: *mut Self,
        #[cfg(feature = "reassembly-router")] router: Option<SessionReassembly>,
    ) {
        wz_session_core::write_fields!(
            at,
            LinkRx {
                #[cfg(feature = "reassembly-router")]
                router: router,
                #[cfg(feature = "reassembly-router")]
                lend: core::cell::Cell::new(None),
                #[cfg(feature = "reassembly-router")]
                place: None,
                placed: None,
                #[cfg(feature = "group")]
                grouped: false,
            } in_place {
                // Any bytes are a `MaybeUninit`, so the room is whole as it lies.
                held => |_: *mut MaybeUninit<Column<L, C, Abi>>| {},
            }
        );
    }

    /// The place a link's pump is written in. Never a group's row's.
    fn link_place(&mut self) -> &mut MaybeUninit<DirectRecord<L, C, Abi>> {
        #[cfg(feature = "group")]
        debug_assert!(!self.grouped, "a group's row holds no link's pump");
        // SAFETY: the field is projected without a read, and `ManuallyDrop` and `MaybeUninit`
        // are each laid out as what they hold.
        unsafe {
            &mut *core::ptr::addr_of_mut!((*self.held.as_mut_ptr()).link)
                .cast::<MaybeUninit<DirectRecord<L, C, Abi>>>()
        }
    }

    /// The link's pump.
    ///
    /// # Safety
    ///
    /// The pump is written: the records beside it are held.
    #[inline(always)]
    unsafe fn link(&self) -> &DirectRecord<L, C, Abi> {
        // SAFETY: by the caller, the `link` field is the one written.
        unsafe { &(*self.held.as_ptr()).link }
    }

    /// [`Self::link`], to step: the pump in `held`, the row's column, so a step can hold it
    /// beside the receive's other fields.
    ///
    /// # Safety
    ///
    /// As [`Self::link`]'s.
    #[inline(always)]
    unsafe fn link_mut(held: &mut MaybeUninit<Column<L, C, Abi>>) -> &mut DirectRecord<L, C, Abi> {
        // SAFETY: by the caller, the `link` field is the one written.
        unsafe { &mut (*held.as_mut_ptr()).link }
    }

    /// Drop the link's pump, leaving the column empty.
    ///
    /// # Safety
    ///
    /// As [`Self::link`]'s, and no step of the pump is under way.
    unsafe fn drop_link(&mut self) {
        // SAFETY: by the caller.
        unsafe { ManuallyDrop::drop(&mut (*self.held.as_mut_ptr()).link) }
    }

    /// The group's handles, `None` while none are written.
    #[cfg(feature = "group")]
    fn group(&self) -> Option<&super::group::GroupPump<SinkOf<L>, C, GroupOf<L>, Abi>> {
        // SAFETY: the `group` field is the one written while `grouped` holds.
        self.grouped
            .then(|| unsafe { &*(*self.held.as_ptr()).group })
    }

    /// [`Self::group`], to step or change: the handles in `held`, the row's column, where
    /// `grouped` says they are written, so a step can hold them beside the receive's other
    /// fields.
    #[cfg(feature = "group")]
    fn group_mut(
        held: &mut MaybeUninit<Column<L, C, Abi>>,
        grouped: bool,
    ) -> Option<&mut super::group::GroupPump<SinkOf<L>, C, GroupOf<L>, Abi>> {
        if !grouped {
            return None;
        }
        // SAFETY: as `Self::group`'s.
        Some(unsafe { &mut *(*held.as_mut_ptr()).group })
    }

    /// [`Self::group`], to change, where nothing else of the receive is reached beside it.
    #[cfg(feature = "group")]
    fn pump_mut(&mut self) -> Option<&mut super::group::GroupPump<SinkOf<L>, C, GroupOf<L>, Abi>> {
        Self::group_mut(&mut self.held, self.grouped)
    }

    /// Take the group's handles out of the column, leaving it empty.
    #[cfg(feature = "group")]
    fn take_group(&mut self) -> Option<super::group::GroupPump<SinkOf<L>, C, GroupOf<L>, Abi>> {
        if !core::mem::take(&mut self.grouped) {
            return None;
        }
        // SAFETY: as `Self::group`'s; the flag let go of first, so the handles are read once.
        Some(unsafe { ManuallyDrop::take(&mut (*self.held.as_mut_ptr()).group) })
    }

    /// The first deadline of a chain the face's Router holds, `u64::MAX` for none: where the
    /// link's buffers rejoin its messages (`reassembly-router` off), none, as zenoh-pico's partial
    /// message waits for its next fragment with no deadline.
    #[inline(always)]
    fn chains_due_ms(&self) -> u64 {
        #[cfg(feature = "reassembly-router")]
        {
            self.router
                .as_ref()
                .map_or(u64::MAX, |router| router.due_ms())
        }
        #[cfg(not(feature = "reassembly-router"))]
        {
            u64::MAX
        }
    }

    /// End the face's chains past their deadline at `now_ms`; nothing where none has one.
    #[inline(always)]
    fn sweep_chains(&mut self, now_ms: u64) {
        #[cfg(feature = "reassembly-router")]
        if let Some(router) = self.router.as_mut() {
            if now_ms >= router.due_ms() {
                router.sweep(now_ms);
            }
        }
        #[cfg(not(feature = "reassembly-router"))]
        let _ = now_ms;
    }

    /// End the chains of the face's link, which is lost: the next link's fragments would be
    /// spliced onto them. The face's Router keys its link's chains by no peer
    /// (`ChainPeers::LINK_KEYED`), so the empty key names them all, and no zid is read for it.
    /// The link's own buffers (`reassembly-router` off) go back to the session's chain buffers
    /// with its pump.
    #[inline(always)]
    fn end_link_chains(&mut self) {
        #[cfg(feature = "reassembly-router")]
        if let Some(router) = self.router.as_mut() {
            let _ended = router.abort_peer(&[]);
        }
    }

    /// Where a join of the group whose place is `face`'s row is given the row
    /// (`GroupFaces::join_group`): the row's group column and its due word, lent by the holder of
    /// the row's read slot, under the session's lock, as the join's handles are the group's face's
    /// too.
    #[cfg(feature = "group")]
    pub(super) fn group_column<'a>(
        &'a mut self,
        face: &DirectFace<L, C, Abi>,
    ) -> super::group::GroupColumn<'a, SinkOf<L>, C, GroupOf<L>, Abi> {
        let row_due = NonNull::from(&face.words.due_word.0);
        // SAFETY: as `Self::link_place`'s.
        let place = unsafe {
            &mut *core::ptr::addr_of_mut!((*self.held.as_mut_ptr()).group)
                .cast::<MaybeUninit<super::group::GroupPump<SinkOf<L>, C, GroupOf<L>, Abi>>>()
        };
        // SAFETY: the `group` field is the one written while `grouped` holds.
        unsafe { super::group::GroupColumn::over(place, &mut self.grouped, row_due) }
    }

    /// Whether the input the link keeps waits for a chain buffer: its pump's last step stopped at a
    /// reliable fragment the session's pool had no buffer for, and the face's Router still finds
    /// none. Such input is not for reading at once: the face is looked at again at each pass, as a
    /// link that waits for a receive buffer is, and read once a chain of any face gives its buffer
    /// back. Read with the pump written and the Router in its place, outside a step.
    // Out of line: asked from the walk's loop and from the facts the read tells, and true only
    // where a pool is contended, it is one body for both.
    #[cfg(feature = "reassembly-router")]
    #[inline(never)]
    fn waits_for_chain_buffer(&self) -> bool {
        // The link's own buffers never leave input to wait (`reassembly-router` off, below).
        self.router.as_ref().is_some_and(|router| {
            // SAFETY: as `Self::lent`'s.
            unsafe { self.link() }.waits_for_chain_buffer() && !router.staging_has_room()
        })
    }

    /// How many chain buffers the session's Routers share are free, as the face's Router reads
    /// them: what a step that gives one back moves (`Session::buffer_back`). None where the link's
    /// own buffers rejoin its messages, and while the Router is lent.
    #[cfg(all(
        feature = "reassembly-router",
        any(feature = "listen", feature = "group")
    ))]
    fn chain_room(&self) -> usize {
        self.router
            .as_ref()
            .map_or(0, |router| router.staging_available())
    }

    /// Never, where the link's own buffers rejoin its messages (`reassembly-router` off): a first
    /// fragment that finds no buffer free ends the link, as zenoh-pico's does, and leaves no input
    /// to wait.
    #[cfg(not(feature = "reassembly-router"))]
    #[inline(always)]
    fn waits_for_chain_buffer(&self) -> bool {
        false
    }

    /// Run `step` on the written pump, with the face's Router lent where its receive looks for it
    /// where the link's fragments rejoin in the Router (`reassembly-router`, its policy on).
    #[inline(always)]
    fn stepped<T>(&mut self, step: impl FnOnce(&mut DirectRecord<L, C, Abi>) -> T) -> T {
        #[cfg(feature = "reassembly-router")]
        {
            let Self {
                held,
                router,
                place,
                ..
            } = self;
            match router {
                Some(router) => Self::lent(held, router, *place, step),
                // SAFETY: as below; the link's own buffers are its pump's, nothing lent.
                None => step(unsafe { Self::link_mut(held) }),
            }
        }
        #[cfg(not(feature = "reassembly-router"))]
        {
            // SAFETY: the receive is walked only while the records beside it are held, exactly
            // while the pump is written in its place (`pump_of`).
            step(unsafe { Self::link_mut(&mut self.held) })
        }
    }

    /// The written pump, `pump`'s place, with the Router lent where its receive looks for it for
    /// the length of `step`.
    #[cfg(feature = "reassembly-router")]
    fn lent<T>(
        held: &mut MaybeUninit<Column<L, C, Abi>>,
        router: &mut SessionReassembly,
        place: Option<RouterPlace>,
        step: impl FnOnce(&mut DirectRecord<L, C, Abi>) -> T,
    ) -> T {
        // SAFETY: the receive is walked only while the records beside it are held, exactly while
        // the pump is written in its place (`pump_of`).
        let pump = unsafe { Self::link_mut(held) };
        // SAFETY: a written pump was placed through `Self::placing`, which wrote the place first.
        let place = unsafe { place.unwrap_unchecked() };
        // The row's read lends its own Router to its own pump, one step at a time: nothing else is
        // lent in the cell, so the step keeps nothing of it to put back.
        RouterLend::over(place).lend_alone_for(router, || step(pump))
    }

    /// The place a link's pump is written in, and what its receive stages its fragments in: where
    /// the face holds a Router, the handle on the cell the receive looks for it in, else buffers of
    /// the link's own, one for each reliability, claimed of the session's chain buffers `chains`.
    /// The row lies where it was made for the session's life, so the cell does too, longer than
    /// any pump it is handed to; the pump is dropped by the holder of the row's read slot
    /// (`DirectFace::drop_pump`), never inside a lend.
    #[cfg(feature = "reassembly-router")]
    fn placing(
        &mut self,
        chains: &ChainSource,
    ) -> (&mut MaybeUninit<DirectRecord<L, C, Abi>>, LinkStage) {
        let stage = if self.router.is_some() {
            // SAFETY: the cell lies in the row, unmoved until the row is dropped, after its pump
            // (`DirectFace::init_at`); it is written by the lend alone, through shared references.
            let place = unsafe { PlacedRef::of_place(NonNull::from(&self.lend)) };
            self.place = Some(place);
            ChosenStage::Router(RouterLend::over(place))
        } else {
            ChosenStage::Own(OwnStage::new(<crate::ChainPolicy as ChainStore<
                crate::arena::LinkCellFlag,
            >>::chains(chains)))
        };
        (self.link_place(), stage)
    }

    /// The place a link's pump is written in, and the buffers its receive rejoins the link's
    /// messages in, one for each reliability, claimed of the session's chain buffers `chains` as
    /// each message's first fragment comes and given back as it ends or the pump goes.
    #[cfg(not(feature = "reassembly-router"))]
    fn placing(
        &mut self,
        chains: &ChainSource,
    ) -> (&mut MaybeUninit<DirectRecord<L, C, Abi>>, LinkStage) {
        let stage = LinkStage::new(<crate::ChainPolicy as ChainStore<
            crate::arena::LinkCellFlag,
        >>::chains(chains));
        (self.link_place(), stage)
    }

    /// Whether the Router is lent where the row's pump looks for it now.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "reassembly-router"
    ))]
    fn router_lent(&self) -> bool {
        self.lend.get().is_some()
    }
}

/// A link's receive as one walk of its row reads it: the row's receive and the gates of the row's
/// peer (`PeerRow::common`), which every unit of the link is judged by, lent for the walk alone.
pub(super) struct RowRx<'r, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
{
    rx: &'r mut LinkRx<L, C, Abi>,
    peer: &'r PeerCommon<LinkWord>,
}

impl<'r, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    RowRx<'r, L, C, Abi>
{
    /// The receive `rx` of the row whose peer's gates are `peer`.
    pub(super) fn of(rx: &'r mut LinkRx<L, C, Abi>, peer: &'r PeerCommon<LinkWord>) -> Self {
        Self { rx, peer }
    }
}

// A link's receive: a group's row is stepped by one walk of its own reads (`Session::step_group`).
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> FaceRx
    for RowRx<'_, L, C, Abi>
{
    fn take_held<F: EventSink>(&mut self, now_ms: u64, most: usize, sink: &mut F) -> usize {
        let peer = self.peer;
        self.rx
            .stepped(|pump| pump.take_input_now(peer, now_ms, most, sink))
    }

    fn let_go(&mut self) {
        // SAFETY: as `LinkRx::lent`'s.
        unsafe { self.rx.link() }.link().let_go_lent();
    }

    fn serve<F: EventSink>(&mut self, now_ms: u64, sink: &mut F) -> bool {
        // SAFETY: as `LinkRx::lent`'s: walked only while the pump is written.
        unsafe { LinkRx::link_mut(&mut self.rx.held) }
            .service_due(now_ms, sink)
            .is_some()
    }

    fn holds_input(&self) -> bool {
        // SAFETY: as `LinkRx::lent`'s.
        unsafe { self.rx.link() }.link().holds_input() && !self.rx.waits_for_chain_buffer()
    }

    fn established(&self) -> bool {
        // SAFETY: as `LinkRx::lent`'s.
        unsafe { self.rx.link() }.handshake_completed()
    }

    fn stands(&self) -> bool {
        // SAFETY: as `LinkRx::lent`'s.
        unsafe { self.rx.link() }.is_established()
    }
}

/// The read column of a face's row (`wz_session_core::face_read`), behind the face's read slot,
/// which a read holds while it steps the pump: the row's receive (`LinkRx`: the link's pump,
/// written in its place here and kept there until it is dropped, the face's Router and, in a
/// group's row, the group's session), and beside it what each step of the pump is handed, held
/// exactly while the pump is written. The row drops it with itself (`drop_receive`).
pub(super) type RowRead<L, C, Abi> = FaceRead<LinkRx<L, C, Abi>, RowRecords<L, C, Abi>>;

/// A face's read slot, behind the form's lock (`PeerRow::slot`).
pub(super) type RowSlot<L, C, Abi> = StateLock<Confined<RowRead<L, C, Abi>>>;

/// What each step of a row's read hands its records out with, beside the row's receive: a link's,
/// from its pump's placing to its drop, or, in a group's row, the group's current join's, from its
/// opening (`group::GroupPump::open_join`) to the group's leave.
// Held in place in the row's read slot for the row's life and never moved by value, as the
// `Option` it replaces was; a build with no group weighs the link's records against no data,
// and boxing them would take the heap once per row, which a row's making never does.
// Laid out by its tag (`repr(u8)`), so a link's records are written where the row keeps them
// (`Self::link_place`).
#[allow(clippy::large_enum_variant)]
#[repr(u8)]
pub(super) enum RowRecords<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    #[expect(dead_code, reason = "written by its tag, never as a value of a frame")]
    Empty = ROW_EMPTY,
    Link(LinkRecords<C, SinkOf<L>, Abi>) = ROW_LINK,
    #[cfg(feature = "group")]
    Group(super::group::GroupRecords<SinkOf<L>, C, GroupOf<L>, Abi>) = ROW_GROUP,
}

/// How long a close that waits for the reader in the seat sleeps between two looks at it
/// (`Session::let_go_link_by`), or for the close under way before it (`Session::close_again`), in
/// microseconds.
#[cfg(feature = "threads")]
pub(super) const READER_LOOK_US: u64 = 10_000;

/// The tag of [`RowRecords::Empty`].
const ROW_EMPTY: u8 = 0;
/// The tag of [`RowRecords::Link`].
const ROW_LINK: u8 = 1;
/// The tag of [`RowRecords::Group`].
#[cfg(feature = "group")]
const ROW_GROUP: u8 = 2;

/// A variant of an enum laid out by its tag (`repr(u8)`) whose one field is of the type `P`, as
/// the representation lays it: a `repr(C)` struct of the tag and then the field.
#[repr(C)]
struct TagLaid<P> {
    tag: u8,
    field: P,
}

/// The place of the one field `P` of the variant whose constructor is `_variant`, of the enum at
/// `this`, which is laid out by its tag (`repr(u8)`), whatever variant it holds: written while
/// `this` holds a variant of no field, whose padding it is, it leaves that value whole. The
/// constructor's type says the field is a `P`; the variant is made of its place and its tag
/// (`write_tag`), never by the constructor's call.
///
/// # Safety
///
/// `E` is `repr(u8)` and `_variant` is the constructor of one of its variants.
unsafe fn field_place<E, P>(this: *mut E, _variant: fn(P) -> E) -> *mut core::mem::MaybeUninit<P> {
    // SAFETY: by the caller's contract the variant is laid out as `TagLaid<P>` (RFC 2195), and a
    // `MaybeUninit<P>` as a `P`.
    unsafe { core::ptr::addr_of_mut!((*this.cast::<TagLaid<core::mem::MaybeUninit<P>>>()).field) }
}

/// Write `tag` as the tag of the enum at `this`, laid out by its tag (`repr(u8)`).
///
/// # Safety
///
/// `E` is `repr(u8)`, `tag` is the tag of one of its variants, and every field of that variant
/// is whole at its place.
unsafe fn write_tag<E>(this: *mut E, tag: u8) {
    // SAFETY: the tag is the first byte of every variant (`TagLaid`); the caller's contract.
    unsafe { this.cast::<u8>().write(tag) }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> RowRecords<L, C, Abi> {
    /// [`Self::Empty`] written at `at`, whose other bytes are left as they lie: they are the padding
    /// of a variant of no field.
    ///
    /// # Safety
    ///
    /// `at` is valid for writes of a `Self`.
    unsafe fn write_empty(at: *mut Self) {
        // SAFETY: the caller's contract; `Empty` has no field, and `ROW_EMPTY` is its tag.
        unsafe { write_tag(at, ROW_EMPTY) }
    }

    /// A link's records, where the row holds them.
    #[inline(always)]
    fn link(&self) -> Option<&LinkRecords<C, SinkOf<L>, Abi>> {
        match self {
            Self::Link(records) => Some(records),
            _ => None,
        }
    }

    /// The place a link's records are made in, where the row keeps them, so they are never a value
    /// of the making's frames: the row holds none from here, what it held let go of, until
    /// [`Self::hold_link`].
    #[inline(always)]
    fn link_place(&mut self) -> &mut core::mem::MaybeUninit<LinkRecords<C, SinkOf<L>, Abi>> {
        self.let_go();
        // SAFETY: `RowRecords` is `repr(u8)` and `Link`'s one field is the records; the place is
        // borrowed from `self` for as long as the answer.
        unsafe { &mut *field_place(self, Self::Link) }
    }

    /// The row holding the link's records written at [`Self::link_place`].
    ///
    /// # Safety
    ///
    /// The records were written whole there, and the row was not written since.
    #[inline(always)]
    unsafe fn hold_link(&mut self) {
        debug_assert!(
            matches!(self, Self::Empty),
            "the row holds none while they are made"
        );
        // SAFETY: the caller's contract; `ROW_LINK` is `Link`'s tag.
        unsafe { write_tag(self, ROW_LINK) }
    }

    /// The place a join's records are made in, as [`Self::link_place`] is a link's.
    #[cfg(feature = "group")]
    #[inline(always)]
    fn group_place(
        &mut self,
    ) -> &mut core::mem::MaybeUninit<super::group::GroupRecords<SinkOf<L>, C, GroupOf<L>, Abi>>
    {
        self.let_go();
        // SAFETY: `RowRecords` is `repr(u8)` and `Group`'s one field is the records; the place is
        // borrowed from `self` for as long as the answer.
        unsafe { &mut *field_place(self, Self::Group) }
    }

    /// The row holding the join's records written at [`Self::group_place`].
    ///
    /// # Safety
    ///
    /// As [`Self::hold_link`]'s.
    #[cfg(feature = "group")]
    #[inline(always)]
    unsafe fn hold_group(&mut self) {
        debug_assert!(
            matches!(self, Self::Empty),
            "the row holds none while they are made"
        );
        // SAFETY: the caller's contract; `ROW_GROUP` is `Group`'s tag.
        unsafe { write_tag(self, ROW_GROUP) }
    }

    /// Let go of the records the row holds, leaving none: they are dropped where they lie, and the
    /// tag alone is written, before them, so a drop that panics leaves none held. Assigned, an
    /// `Empty` is a value of the frame, whose bytes the assignment brings into the row's room.
    #[inline(always)]
    fn let_go(&mut self) {
        // SAFETY: `RowRecords` is `repr(u8)`, so the tag is not of the field's bytes; the field is
        // the one the tag said is written, and once the tag says none it is dropped here alone.
        unsafe {
            match self {
                Self::Empty => {}
                Self::Link(_) => {
                    let field = field_place(self, Self::Link);
                    write_tag(self, ROW_EMPTY);
                    (*field).assume_init_drop();
                }
                #[cfg(feature = "group")]
                Self::Group(_) => {
                    let field = field_place(self, Self::Group);
                    write_tag(self, ROW_EMPTY);
                    (*field).assume_init_drop();
                }
            }
        }
    }
}

/// What a departed face's place holds of the link it lost (`Session::departed_places`).
#[cfg(all(
    test,
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "liveliness"
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DepartedPlace {
    /// The place in the face table.
    pub(crate) at: usize,
    /// Whether the face's record holds a link other than none.
    pub(crate) link_held: bool,
    /// Whether the face's record holds what the link's peer said of itself (`UpFacts`).
    pub(crate) facts_held: bool,
    /// Whether the row's gate holds a link its sends resolve.
    pub(crate) gate_live: bool,
}

/// The rows of the faces a quiet pass's wait found ready, a bit a row, read off the rows the
/// found entries name (`LinkWait::face_row`), as zenoh-pico's wait marks each peer it found
/// ready on the peer itself (`_z_unicast_wait_iter_set_ready`): a face's step asks its own row,
/// with no search of what the wait found. One set the pump holds across its passes
/// (`Session::pump`), which each pass makes anew and lends its turn (`QuietPass::ready`).
#[cfg(any(feature = "listen", feature = "group"))]
type ReadyRows = wz_session_core::handed::FaceSlots<{ crate::arena::FACE_SLOT_WORDS }>;

/// Every face's entry names its row, so the rows a wait found are every face it found.
#[cfg(any(feature = "listen", feature = "group"))]
const _: () = assert!(crate::arena::MAX_FACE_SETS <= wz_runtime_coop::session_drive::FACE_ROWS);

/// What a read's pass read with nothing of the session held (`Session::pass_reading`), the
/// rows its wait found ready aside, which the wait's end marked in the pump's set (`ReadyRows`).
#[cfg(any(feature = "listen", feature = "group"))]
#[derive(Clone, Copy)]
struct PassReading {
    /// The session's clock, in microseconds.
    now_us: u64,
    /// The same reading on the epoch the links' sessions measure on.
    now_ms: u64,
    /// Whether every face is to be read as ready: the read made no wait on its entries.
    every: bool,
    /// Whether the step's door read of the rows this pass turns that input came and nothing else
    /// (`Session::turn_marked`).
    marked: bool,
}

#[cfg(any(feature = "listen", feature = "group"))]
impl PassReading {
    /// The pass at this reading, whose wait found the rows `ready` ready.
    fn with(self, ready: &ReadyRows) -> QuietPass<'_> {
        QuietPass {
            now_us: self.now_us,
            now_ms: self.now_ms,
            ready,
            every: self.every,
            marked: self.marked,
        }
    }
}

/// What a read leaves its caller to report by (`Session::report_read`), and what the door before it
/// leaves the read (`Session::stands_quiet`). It lies in the frame of the program's call, under
/// everything the read reaches, so it holds two words.
#[derive(Clone, Copy, Default)]
pub(crate) struct StepRead {
    /// The clock as the read last read it, 0 where it left no reading. A report of the dial role's
    /// face alone reads the clock in its own hold.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(crate) now_us: u64,
    /// How long from there nothing is due, where a step that found nothing read every due to know
    /// it (`Session::step_asks`, `Session::seat_wait`): the report then reads none of them again.
    /// One a read begins with is its door's, which found links marked since the last look and all
    /// else that look read standing: the read takes it, and turns their rows with no look of its own
    /// (`Session::turn_marked`).
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(crate) left_us: Option<core::num::NonZeroU64>,
}

/// What a step bounded at nothing finds of the session by asking its links' stack alone
/// (`Session::step_asks`).
#[cfg(any(feature = "listen", feature = "group"))]
enum StepFinds {
    /// No link holds anything and nothing is due: the step is over.
    Nothing,
    /// Something is owed a turn, the rows with input marked for it: the step has its rows turned.
    Owed,
    /// The stack could not tell of every link: the step gathers its wait and looks.
    Untold,
}

/// What a read's pass read once its wait was over (`PassReading`): the reading of the clock its
/// faces' steps are made at, and, where the session takes faces past the dial role's (`listen` or
/// `group`), what the read's wait found ready, lent from the pump's set. Where the dial role's face
/// is the only face, the reading the pass's own entry made (`Session::pass_books`).
struct QuietPass<'r> {
    /// The session's clock, in microseconds.
    now_us: u64,
    /// The same reading on the epoch the links' sessions measure on.
    now_ms: u64,
    /// The rows of the faces the wait found ready.
    #[cfg(any(feature = "listen", feature = "group"))]
    ready: &'r ReadyRows,
    /// Whether every face is to be read as ready: the read made no wait on its entries.
    #[cfg(any(feature = "listen", feature = "group"))]
    every: bool,
    /// Whether the rows this pass turns are owed their step and have nothing due, read already
    /// (`PassReading::marked`).
    #[cfg(any(feature = "listen", feature = "group"))]
    marked: bool,
    /// A pass that keeps no waits lends nothing of the pump's set.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    lent: PhantomData<&'r ()>,
}

/// What the session's one reader owns while it sits in the reader's seat (`Session::seat`),
/// from one read to the next: the rows its waits are put in, and where reads lead and
/// follow each other the rows lent to the steps of the reads that led before (`leader_seat`). One reader holds it at a time and hands it to the next
/// whole, so what it holds is read and written by the seat's holder alone.
pub(crate) struct ReaderOwn {
    /// The rows each wait is put in: the faces' entries kept from one to the next while the rows
    /// they were read off tell the same (`Self::faces`), the session's while nothing of its links
    /// moved (`SessionWaits::KEPT`).
    room: WaitRows,
    /// What the faces' entries in `room` were read after (`Session::look_rows`).
    #[cfg(any(feature = "listen", feature = "group"))]
    faces: wz_runtime_coop::faces::FacesNamed,
    /// What the last wait left the reader to know of the session's entries.
    #[cfg(any(feature = "listen", feature = "group"))]
    waits: SessionWaits,
    /// The bits of what the entries in `room` name beside the faces' input, a port or a dial, while
    /// `SessionWaits::MARKED` stands.
    #[cfg(any(feature = "listen", feature = "group"))]
    others: u32,
    /// The rows whose faces another read steps now, as the reads that led last left them.
    #[cfg(wz_leaders)]
    lent: LentSet,
    /// The row a pass that leaves faces to the read that leads next reaches its faces from, the
    /// one after the face the last pass claimed: such a pass claims one face
    /// (`Session::leaves_to_follower`), and one that always began at the first row would leave the
    /// faces after it to no read while the first ones are owed a turn on and on.
    #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
    from: usize,
    /// The ports the reader's last wait found ready, marked as it ended (`Session::mark_found`)
    /// and asked by the session's turn after its pass (`Session::accept_links`).
    #[cfg(feature = "listen")]
    ports: PortsFound,
}

/// What the reader knows of its session's waits from one wait to the next, a bit each.
#[cfg(any(feature = "listen", feature = "group"))]
#[derive(Clone, Copy, PartialEq, Eq)]
struct SessionWaits(u8);

#[cfg(any(feature = "listen", feature = "group"))]
impl SessionWaits {
    /// The session's entries are put anew by the next wait (`Session::seat_wait`): after a turn of
    /// the session that a move of the links owed, as each change of what they name does, and
    /// before one that takes a connection (`Session::session_turn`).
    const ANEW: Self = Self(0);
    /// The session's entries in `ReaderOwn::room` are kept for the next wait.
    const KEPT: Self = Self(1);
    /// The session's entries, not kept for the next wait since a dial's answer is one, still name
    /// everything the session's half waits on: from the wait that put them until a pass turns a
    /// row, which may answer the dial or begin another (`Session::step_asks`).
    const DIALS_NAMED: Self = Self(1 << 1);
    /// The session waits on an entry its stack keeps no word of (`LinkHolds::Untold`), a socket of
    /// the system's: asked again it would answer the same, so a step gathers its wait without
    /// asking (`Session::step_asks`), until the links move.
    const UNTOLD: Self = Self(1 << 2);
    /// A port is asked at every step (`LinkSupervisor::ports_to_ask`), as the last wait that put
    /// the ports' entries left them: the session's turn is then owed at each pass
    /// (`Session::end_pass`).
    #[cfg(feature = "listen")]
    const ASKS_PORTS: Self = Self(1 << 3);
    /// The reader's last wait found the scouting group's socket ready, which the session's turn
    /// after its pass answers (`Session::session_turn`).
    #[cfg(feature = "scout-answer")]
    const SCOUTS: Self = Self(1 << 4);
    /// The bits the last look left (`Session::quiet`) are those of everything the entries in
    /// `ReaderOwn::room` name, but the session's wake: from the look that asked each of them
    /// (`Session::step_asks`) until a wait is gathered anew.
    const MARKED: Self = Self(1 << 5);

    /// Whether any of `marks` is set.
    #[inline(always)]
    fn any(self, marks: Self) -> bool {
        self.0 & marks.0 != 0
    }

    /// Set `marks` where `on`, else clear them.
    #[inline(always)]
    fn set(&mut self, marks: Self, on: bool) {
        if on {
            self.0 |= marks.0;
        } else {
            self.0 &= !marks.0;
        }
    }
}

/// Whether the stack of `waits` ever tells what a link holds (`LinkWaits::TELLS`), known when
/// compiled, so a build over sockets alone leaves the asking out.
#[cfg(any(feature = "listen", feature = "group"))]
#[inline(always)]
fn tells_what_is_held<W: wz_runtime_coop::session_drive::LinkWaits>(_: &W) -> bool {
    W::TELLS
}

impl ReaderOwn {
    /// What a reader owns before its first read: the rows `room` the open made.
    pub(crate) fn new(room: WaitRows) -> Self {
        Self {
            room,
            #[cfg(any(feature = "listen", feature = "group"))]
            faces: wz_runtime_coop::faces::FacesNamed::UNTOLD,
            #[cfg(any(feature = "listen", feature = "group"))]
            waits: SessionWaits::ANEW,
            #[cfg(any(feature = "listen", feature = "group"))]
            others: u32::MAX,
            #[cfg(wz_leaders)]
            lent: LentSet::new(),
            #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
            from: 0,
            #[cfg(feature = "listen")]
            ports: PortsFound::NONE,
        }
    }

    /// The links moved: the next wait puts the session's entries anew, and the next step asks
    /// their stack again.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn links_moved(&mut self) {
        self.waits.set(SessionWaits::KEPT, false);
        self.waits.set(SessionWaits::UNTOLD, false);
    }

    /// Whether a step bounded at nothing asks the links' stack what they hold
    /// (`Session::step_asks`): the entries of the last wait still name everything the session
    /// waits on, and none is one the stack keeps no word of.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn asks_links(&self) -> bool {
        !self.waits.any(SessionWaits::UNTOLD)
            && (self.waits.any(SessionWaits::KEPT) || self.waits.any(SessionWaits::DIALS_NAMED))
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

/// A place for the claim of each row of the face table (`Claim`), laid out by the open in the
/// session's arena as the reader's waits are (`ArenaPlan::lay_claims`), and held by the engine for
/// its life. The claim of a face lies in that face's place from the claim to the give-back, reached
/// only by the read that holds the face's read slot, which the claim itself holds: two reads that
/// lead passes one after another claim different faces, so they write different places. A pass
/// writes the claims it makes and no others, where a list with a row for every face of the table,
/// made in the read's frame at each pass, was written whole and then copied whole into the
/// give-back.
#[cfg(wz_leaders)]
pub(super) struct ClaimRoom<L, C, Abi> {
    /// The first place, `rows` of them in a row.
    places: NonNull<u8>,
    /// How many places there are, the rows of the face table the open laid out.
    rows: usize,
    _claims: PhantomData<ClaimsOf<L, C, Abi>>,
}

/// The engine's types a claim room's places are laid out for, named as a function's answer: the
/// room holds claims of them (`Claim`) and owns none of them.
#[cfg(wz_leaders)]
type ClaimsOf<L, C, Abi> = fn() -> (L, C, Abi);

// SAFETY: a place is reached only by the thread that holds the read slot of its face, through the
// claim that holds it (`Claims`), and is empty while no read holds a claim; the room itself is the
// engine's, written by nobody past the open.
#[cfg(wz_leaders)]
unsafe impl<L, C, Abi> Send for ClaimRoom<L, C, Abi> {}

// SAFETY: as for `Send`: the threads that reach the room at once reach different places, each
// under the read slot of its own face.
#[cfg(wz_leaders)]
unsafe impl<L, C, Abi> Sync for ClaimRoom<L, C, Abi> {}

#[cfg(wz_leaders)]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> ClaimRoom<L, C, Abi> {
    /// The bytes of the place of one claim, which a plan lays out a place of for each set of face
    /// tables (`crate::arena::claim_rows`).
    pub(super) const CLAIM_BYTES: usize = core::mem::size_of::<Claim<'static, L, C, Abi>>();

    /// The places of the claims of `face_sets` sets (`crate::arena::claim_rows`), at `at` of
    /// `laid`, where the session's plan laid them out (`ArenaPlan::lay_claims`): the room takes
    /// nothing of the allocator and gives nothing back, the arena's owner giving the places back
    /// with the session's image.
    ///
    /// # Safety
    /// The plan of `laid` laid out the places at `at`, `crate::arena::claim_rows(face_sets)` of
    /// [`Self::CLAIM_BYTES`], for this room alone, and the arena outlives the room.
    pub(super) unsafe fn laid(
        laid: &wz_session_core::bounded::Laid,
        at: wz_session_core::bounded::At,
        face_sets: usize,
    ) -> Self {
        const {
            assert!(
                core::mem::align_of::<Claim<'static, L, C, Abi>>()
                    <= wz_session_core::bounded::ARENA_ALIGN,
                "a claim asks for more alignment than an arena's spans start on"
            )
        };
        let rows = crate::arena::claim_rows(face_sets);
        Self {
            places: laid.span(at, rows.saturating_mul(Self::CLAIM_BYTES)),
            rows,
            _claims: PhantomData,
        }
    }

    /// The place of the claim of the row `at`, `None` past the rows the room holds.
    fn place<'s>(&'s self, at: usize) -> Option<NonNull<Claim<'s, L, C, Abi>>> {
        if at >= self.rows {
            return None;
        }
        // SAFETY: `at` is one of the room's `rows` places, laid out as an array of claims.
        Some(unsafe { self.places.cast::<Claim<'s, L, C, Abi>>().add(at) })
    }
}

/// The faces a read that led a pass claimed for its turns (`Session::lead`), made in the
/// reader's seat and given back once the read stood up and turned them (`Session::give_back`):
/// each in its row's place of the engine's room (`ClaimRoom`), the rows it holds noted, each row
/// once at most. Its claims are let go of, each face's read slot with it, as it is cleared or
/// dropped.
#[cfg(wz_leaders)]
struct Claims<'s, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    room: &'s ClaimRoom<L, C, Abi>,
    /// The rows whose places hold a claim of this read's.
    rows: LentSet,
    /// How many they are.
    held: usize,
}

#[cfg(wz_leaders)]
impl<'s, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    Claims<'s, L, C, Abi>
{
    /// No claim, in `room`.
    fn new(room: &'s ClaimRoom<L, C, Abi>) -> Self {
        Self {
            room,
            rows: LentSet::new(),
            held: 0,
        }
    }

    /// Hold `claim` in its face's place; handed back where the room has no place for the face's
    /// row or this read holds a claim of it already.
    fn push(&mut self, claim: Claim<'s, L, C, Abi>) -> Result<(), Claim<'s, L, C, Abi>> {
        let at = claim.face.at();
        let Some(place) = self.room.place(at).filter(|_| !self.rows.holds(at)) else {
            return Err(claim);
        };
        // SAFETY: the place is empty: a claim of the row holds the face's read slot, which this
        // claim holds now, and this read holds none of it; no other thread reaches the place
        // while the slot is held.
        unsafe { place.as_ptr().write(claim) };
        self.rows.lend(at);
        self.held = self.held.saturating_add(1);
        Ok(())
    }

    /// Whether it holds no claim.
    fn is_empty(&self) -> bool {
        self.held == 0
    }

    /// Its claims, in the order of their rows.
    fn iter(&self) -> impl Iterator<Item = &Claim<'s, L, C, Abi>> + '_ {
        let room = self.room;
        self.rows.iter().filter_map(move |at| {
            // SAFETY: the place of a row this read holds a claim of, written by `Self::push` and
            // reached by this read alone until it is cleared.
            room.place(at).map(|place| unsafe { &*place.as_ptr() })
        })
    }

    /// Its claims, in the order of their rows, each to change.
    fn iter_mut(&mut self) -> impl Iterator<Item = &mut Claim<'s, L, C, Abi>> + '_ {
        let room = self.room;
        self.rows.iter().filter_map(move |at| {
            // SAFETY: as for `Self::iter`; each row is yielded once, so no two references reach
            // one place.
            room.place(at).map(|place| unsafe { &mut *place.as_ptr() })
        })
    }

    /// Let go of every claim, each face's read slot with it, in the order of their rows.
    fn clear(&mut self) {
        let room = self.room;
        for at in self.rows.iter() {
            if let Some(place) = room.place(at) {
                // SAFETY: the place holds this read's claim, dropped here once: its row is
                // taken out of the read's rows below.
                unsafe { place.as_ptr().drop_in_place() };
            }
        }
        self.rows = LentSet::new();
        self.held = 0;
    }
}

#[cfg(wz_leaders)]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Drop
    for Claims<'_, L, C, Abi>
{
    fn drop(&mut self) {
        self.clear();
    }
}

/// A face a read claimed in the pass it led (`Session::lead`), its read slot held from the
/// claim to the give-back.
#[cfg(wz_leaders)]
struct Claim<'s, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    face: &'s DirectFace<L, C, Abi>,
    held: HeldSlot<'s, L, C, Abi>,
    /// Whether the face could go to a thread of the read team as it was claimed
    /// (`Session::ownable`): a turn that brings it up gives it to one as the claim is given
    /// back (`Session::returning`).
    #[cfg(wz_owners)]
    was_ownable: bool,
}

/// What a read gives back of the faces it claimed (`Session::returning`).
#[cfg(wz_leaders)]
struct Returning {
    /// Their rows.
    rows: LentSet,
    /// Whether one brings what a wait that leaves it out would miss.
    brings: bool,
    /// The earliest of their dues.
    due_us: u64,
}

/// What a read asks of the pass it leads (`Session::lead`).
#[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
#[derive(Clone, Copy)]
struct Lead {
    /// The longest the pass waits, in microseconds.
    most_us: u64,
    /// Whether the read task's read leads it.
    task: bool,
}

/// A face a read turns once it stood up from the pass it led (`Session::step_lent`), counted
/// while it is (`Takes::steps_inside`, and its row's bit in `Takes::rows_stepping` for the first
/// 64 rows), and a turn of a face another read turns at the same time counted
/// (`Takes::rows_stepped_twice`).
#[cfg(all(test, wz_leaders))]
struct RowStepping<'t> {
    takes: &'t super::Takes,
    bit: u64,
}

#[cfg(all(test, wz_leaders))]
impl<'t> RowStepping<'t> {
    fn enter(takes: &'t super::Takes, at: usize) -> Self {
        let bit = if at < 64 { 1 << at } else { 0 };
        if takes.rows_stepping.fetch_or(bit, Ordering::SeqCst) & bit != 0 {
            takes.rows_stepped_twice.fetch_add(1, Ordering::SeqCst);
        }
        let inside = takes.steps_inside.fetch_add(1, Ordering::SeqCst) + 1;
        takes.steps_most.fetch_max(inside, Ordering::SeqCst);
        Self { takes, bit }
    }
}

#[cfg(all(test, wz_leaders))]
impl Drop for RowStepping<'_> {
    fn drop(&mut self) {
        self.takes
            .rows_stepping
            .fetch_and(!self.bit, Ordering::SeqCst);
        self.takes.steps_inside.fetch_sub(1, Ordering::SeqCst);
    }
}

// No row lent where a session has one reader. Where reads lead, what lends none does so in the
// type of the leaders' (`leader_seat::NONE_LENT`), so each build holds one body of what is asked
// with the rows lent.
#[cfg(not(wz_leaders))]
const NONE_LENT: wz_runtime_coop::faces::NoRowsLent = wz_runtime_coop::faces::NoRowsLent;

/// What a read's wait leaves its turn of the rows (`Session::pump`), what its wait found
/// ready lent for `'r` from the pump's set. What the wait found was marked where its readers read
/// it as it ended (`Session::mark_found`), and nothing after reads the reader's rows.
#[cfg(any(feature = "listen", feature = "group"))]
struct Waited<'r> {
    /// The pass's reading, which its faces are stepped at, looked at only where due.
    pass: QuietPass<'r>,
    /// The time a group's step is to wait in its receive, where the one input the read would
    /// wait on is a group's (`Session::seat_wait`).
    #[cfg(feature = "group")]
    awaited_us: Option<u64>,
    /// Whether the wait found nothing and left nothing owed (`Session::pump_wait`) in a session
    /// that joins groups, whose rows every pass turns: the read task's run of passes ends there.
    #[cfg(feature = "group")]
    idle: bool,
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
    fn held_of<L: CoopLinks + 'static, Abi: EngineCallbacks>(
        &self,
        link: &DirectWire<'_, L, C, Abi>,
    ) -> Option<Option<&'a LinkSession<C, D>>> {
        match self.held {
            #[cfg(not(wz_plans))]
            Held::Each => None,
            Held::Alone { face, wire, .. } => link.end().is_of(face).then_some(wire),
            Held::Deciding => None,
        }
    }

    /// What a take that holds no face's place holds of the faces: the one that decides a publish
    /// (`Session::put_on_faces`), its own place [`DECIDING`] asked when it finds the session
    /// held, and an operation's decision into a plan (`Session::begin_plan`).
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
    pub(super) fn held_wire<L: CoopLinks + 'static, Abi: EngineCallbacks>(
        &self,
        link: &DirectWire<'_, L, C, Abi>,
    ) -> Option<Option<&'a LinkSession<C, D>>> {
        self.held_of(link)
    }

    /// The wire of the dial role's face, which every record's link names in a build that takes
    /// no other: always reached through the hold, so no send under it falls back to a try.
    #[cfg(wz_dial_alone)]
    #[inline(always)]
    pub(super) fn held_wire<L: CoopLinks + 'static, Abi: EngineCallbacks>(
        &self,
        _link: &DirectWire<'_, L, C, Abi>,
    ) -> Option<Option<&'a LinkSession<C, D>>> {
        Some(self.wire)
    }

    /// No place is held where the session's lock keeps every value a link is lent
    /// (`wz_one_lock`): a send reaches the dial role's face by a try of its place under that lock.
    #[cfg(all(not(any(feature = "listen", feature = "group")), wz_one_lock))]
    #[inline(always)]
    pub(super) fn held_wire<L: CoopLinks + 'static, Abi: EngineCallbacks>(
        &self,
        _link: &DirectWire<'_, L, C, Abi>,
    ) -> Option<Option<&'a LinkSession<C, D>>> {
        None
    }

    /// Whether the hold says, before any send, that no send through it reaches a link: where it
    /// holds the dial role's place alone, while that place holds no wire, which a try of it would
    /// not find either.
    #[cfg(wz_dial_alone)]
    #[inline(always)]
    pub(super) fn lends_no_link(&self) -> bool {
        self.wire.is_none()
    }

    /// Whether the hold says, before any send, that no send through it reaches a link: never,
    /// where the face's place a send goes through is found by the send alone (`Self::held_wire`),
    /// and where the session's lock keeps every value a link is lent (`wz_one_lock`).
    #[cfg(any(wz_face_places, wz_one_send_place, wz_one_lock))]
    #[inline(always)]
    pub(super) fn lends_no_link(&self) -> bool {
        false
    }

    /// No face's place is held where the faces share the session's lock as their one place: every
    /// send reaches its face by a try of the face's place.
    #[cfg(wz_one_send_place)]
    #[inline(always)]
    pub(super) fn held_wire<L: CoopLinks + 'static, Abi: EngineCallbacks>(
        &self,
        _link: &DirectWire<'_, L, C, Abi>,
    ) -> Option<Option<&'a LinkSession<C, D>>> {
        None
    }

    /// Whether a send of this hold tells a group now, through a try of the group's row's send
    /// place (`group::GroupFace::tell_now`), as it lends each face's link: an operation of a build
    /// of one thread does (`Held::Each`); a publish's leg tells no group here.
    #[cfg(all(wz_face_places, not(wz_plans), feature = "group"))]
    pub(super) fn tells_groups(&self) -> bool {
        matches!(self.held, Held::Each)
    }

    /// Never where the build writes plans: an operation tells a group through its plan
    /// (`replay::Legs::tell_group`), and a hold that sends now, the lap of one face's replay,
    /// tells none.
    #[cfg(all(wz_face_places, wz_plans, feature = "group"))]
    pub(super) fn tells_groups(&self) -> bool {
        false
    }

    /// Always where the faces share one send place: the hold reaches every face, and every
    /// group's row by a try of its place.
    #[cfg(all(wz_one_send_place, feature = "group"))]
    pub(super) fn tells_groups(&self) -> bool {
        true
    }

    /// The wire of the face a publish's leg holds alone, while its place holds one: what the
    /// leg's send writes with that face's send place held and nothing of the session. `None`
    /// for a hold that reaches every face, or a place that holds no link.
    #[cfg(wz_face_writes)]
    pub(super) fn alone_wire(&self) -> Option<&'a LinkSession<C, D>> {
        match self.held {
            Held::Alone { wire, .. } => wire,
            _ => None,
        }
    }

    /// The dial role's wire, while its place holds one: every leg holds that face alone.
    #[cfg(all(
        wz_alone_sends,
        not(any(feature = "listen", feature = "group", wz_send_lock))
    ))]
    pub(super) fn alone_wire(&self) -> Option<&'a LinkSession<C, D>> {
        self.wire
    }

    /// None where the faces share one send place: the one leg holds no face's alone.
    #[cfg(all(wz_alone_sends, all(wz_one_send_place, not(wz_send_lock))))]
    pub(super) fn alone_wire(&self) -> Option<&'a LinkSession<C, D>> {
        None
    }

    /// The place of the face a publish's leg holds alone, which a droppable leg that finds the
    /// session held answers for (`LinkRooms::for_held`); `None` for a hold that reaches every
    /// face.
    #[cfg(all(feature = "push", wz_face_places))]
    pub(super) fn leg_place(&self) -> Option<usize> {
        match self.held {
            #[cfg(not(wz_plans))]
            Held::Each => None,
            Held::Alone { at, .. } => Some(at),
            Held::Deciding => Some(DECIDING),
        }
    }

    /// Whether the read of the face a publish's leg holds alone owes its link answers it had no
    /// room for, which no send that waits for room goes before (`Session::passes_over`): read
    /// off the face the walk found, so the leg does not find it by its place again.
    #[cfg(all(feature = "push", wz_face_places))]
    pub(super) fn owes_first(&self) -> bool {
        #[cfg(all(wz_behind_waiters, feature = "queryable"))]
        if let Held::Alone { face, .. } = self.held {
            return face.owes();
        }
        false
    }

    /// The dial role's face, at the first place, which every leg holds alone.
    #[cfg(all(
        feature = "push",
        not(any(wz_one_link, feature = "listen", feature = "group", wz_send_lock))
    ))]
    pub(super) fn leg_place(&self) -> Option<usize> {
        Some(0)
    }

    /// None where the faces share one send place: the one leg reaches every face.
    #[cfg(all(feature = "push", wz_one_send_place, not(wz_send_lock)))]
    pub(super) fn leg_place(&self) -> Option<usize> {
        None
    }
}

/// What an operation holds where the dial role's face is the only face
/// (`Session::live_on_link`): the session's state, and the face's send place, taken before
/// it, both let go of in one body as the hold drops, the session's lock first.
#[cfg(not(any(feature = "listen", feature = "group", wz_send_lock)))]
struct DialHeld<'a, L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
{
    core: ManuallyDrop<LiveCore<'a, L, C, Abi>>,
    send: ManuallyDrop<Option<DirectSend<'a, L, C, Abi>>>,
    /// The link's session `send` reaches, found once as the place was held: it lies in the face's
    /// place, not in the hold, so it stays where it is while the hold is moved and kept.
    #[cfg(wz_dial_wire)]
    wire: Option<NonNull<LinkSessionOf<C, L>>>,
}

#[cfg(not(any(feature = "listen", feature = "group", wz_send_lock)))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    DialHeld<'_, L, C, Abi>
{
    /// The session's state, and what an operation sends through: the face's wire while its
    /// place is held and holds one.
    #[inline(always)]
    fn parts(&mut self) -> (&mut EngineState<L, C, Abi>, LinkTxOf<'_, C, L>) {
        // SAFETY: the wire lies in the face's place, which does not move (`DirectFace`) and which
        // `send` holds for as long as `self` lives, so no other holder reaches it meanwhile; the
        // operation reaches it only through the shared borrow handed out here, which ends with
        // the borrow of `self`, and nothing of `self` writes it.
        #[cfg(wz_dial_wire)]
        let wire = self.wire.map(|wire| unsafe { wire.as_ref() });
        (
            &mut self.core.0,
            FaceTx {
                #[cfg(wz_dial_wire)]
                wire,
                #[cfg(not(wz_dial_wire))]
                every: PhantomData,
            },
        )
    }
}

#[cfg(not(any(feature = "listen", feature = "group", wz_send_lock)))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Drop
    for DialHeld<'_, L, C, Abi>
{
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
/// state and from the receive part the read steps (`RowRead`): the link's session, which a send
/// writes, and what the place holds of the link beside it. The pump's stack is the link's own, so
/// the parts name it.
pub(super) struct DirectParts<
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
> {
    /// What a send writes: the link's session, which the session's sends are lent, or, in a
    /// group's row, the group's send part, with what the place keeps beside it.
    tx: RowSend<L, C>,
    /// What the link's parts keep beside its session, a group's link's among them. Declared
    /// after the send part, so its handle on the actions goes before them.
    link: Option<LinkCells<L, C, Abi>>,
    of: PhantomData<fn() -> L>,
}

/// The send part of a group's row over the stack `L` (`group::GroupTx`).
#[cfg(feature = "group")]
pub(super) type GroupTxOf<L, C> = super::group::GroupTx<SinkOf<L>, C>;

/// A hold of a group's row's send place, as a get's leg to the group holds it before the
/// session's lock (`Session::issue_order`): the group's send part, held until the hold drops.
#[cfg(feature = "group")]
pub(super) struct GroupRowHold<
    'a,
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
> {
    /// Let go of in the hold's own drop, as the lock under it is.
    send: ManuallyDrop<DirectSend<'a, L, C, Abi>>,
    /// The session's send lock the hold was taken after, let go of after the place
    /// (`Session::group_row_place`).
    #[cfg(wz_send_lock)]
    lock: ManuallyDrop<Option<super::SendHeld<'a>>>,
}

#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Drop
    for GroupRowHold<'_, L, C, Abi>
{
    // Out of line, as `LiveCore`'s drop is: a look of a group's row ends its hold at several
    // places, each a copy of both let-goes inlined.
    #[inline(never)]
    fn drop(&mut self) {
        // SAFETY: this is the hold's drop, so the place is let go of once and nothing reads it
        // after; it goes before the lock, which was taken before it.
        unsafe { ManuallyDrop::drop(&mut self.send) };
        // SAFETY: as the place's, once and last.
        #[cfg(wz_send_lock)]
        unsafe {
            ManuallyDrop::drop(&mut self.lock)
        };
    }
}

#[cfg(feature = "group")]
impl<'a, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    GroupRowHold<'a, L, C, Abi>
{
    /// The hold of the row's place `send` holds, taken after no send lock.
    fn of(send: DirectSend<'a, L, C, Abi>) -> Self {
        Self {
            send: ManuallyDrop::new(send),
            #[cfg(wz_send_lock)]
            lock: ManuallyDrop::new(None),
        }
    }

    /// The hold, keeping `lock`, the session's send lock it was taken after, until it drops.
    #[cfg(wz_send_lock)]
    pub(super) fn keeping(mut self, lock: super::SendHeld<'a>) -> Self {
        self.lock = ManuallyDrop::new(Some(lock));
        self
    }
}

#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    GroupRowHold<'_, L, C, Abi>
{
    /// The group's send part the held place holds.
    pub(super) fn tx(&mut self) -> Option<&GroupTxOf<L, C>> {
        self.send.tx().and_then(|tx| tx.group())
    }
}

/// A step's own sends are made through the hold the read took of the group's row's send place.
#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> super::group::HeldRow
    for GroupRowHold<'_, L, C, Abi>
{
    type Sink = SinkOf<L>;
    type Clock = C;

    fn tx(&mut self) -> Option<&GroupTxOf<L, C>> {
        GroupRowHold::tx(self)
    }
}

/// A publish's send on a row, a face's or a group's, marked on the row (`DirectFace::put_holds`)
/// for as long as this lives, which the publish makes inside its hold of the row's send place.
/// Both writes are made under that hold, whose let-go orders the clear before the next holder's
/// take.
#[cfg(wz_put_marks)]
struct PutOnRow<'a>(&'a AtomicBool);

#[cfg(wz_put_marks)]
impl<'a> PutOnRow<'a> {
    fn enter(mark: &'a AtomicBool) -> Self {
        mark.store(true, Ordering::Relaxed);
        Self(mark)
    }
}

#[cfg(wz_put_marks)]
impl Drop for PutOnRow<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// What a send writes through a row's send place (`SendParts::Tx`), and what the place keeps
/// beside it, reached through a hold of the place alone (`FaceSite::hold_send`), so the place's
/// lock is the lock of all of it and the row keeps no lock of its own.
pub(super) struct RowSend<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The link's session or the group's send part.
    part: RowTx<L, C>,
}
/// Where what a place is owed is sent (`Session::write_owed`): the link it holds, or the group
/// whose row it is.
#[cfg(wz_owes_answers)]
pub(super) enum OwedOn<'a, L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The link's send half.
    Link(&'a LinkActions<C, SinkOf<L>>),
    /// The group's send part.
    #[cfg(feature = "group")]
    Group(&'a super::group::GroupTx<SinkOf<L>, C>),
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> RowSend<L, C> {
    /// `part`, the place keeping nothing beside it.
    fn of(part: RowTx<L, C>) -> Self {
        Self { part }
    }

    /// The link's session, while the row is a link's.
    pub(super) fn wire(&self) -> Option<&LinkSessionOf<C, L>> {
        self.part.wire()
    }

    /// The group's send part, while the row is a group's.
    #[cfg(feature = "group")]
    pub(super) fn group(&self) -> Option<&GroupTxOf<L, C>> {
        self.part.group()
    }
}

/// A link's session, or, where the row is a group's, the group's send part (`group::GroupTx`).
pub(super) enum RowTx<L: CoopLinks + 'static, C: ClockSource + 'static> {
    /// The session of the link, up or in its handshake.
    Link(LinkSessionOf<C, L>),
    /// The send part of the group whose row this is.
    #[cfg(feature = "group")]
    Group(GroupTxOf<L, C>),
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static> RowTx<L, C> {
    /// The link's session, while the row is a link's.
    pub(super) fn wire(&self) -> Option<&LinkSessionOf<C, L>> {
        match self {
            Self::Link(session) => Some(session),
            #[cfg(feature = "group")]
            Self::Group(_) => None,
        }
    }

    /// The group's send part, while the row is a group's.
    #[cfg(feature = "group")]
    pub(super) fn group(&self) -> Option<&GroupTxOf<L, C>> {
        match self {
            Self::Group(group) => Some(group),
            Self::Link(_) => None,
        }
    }
}

/// What a link's parts keep beside what sends on it (`DirectParts`).
struct LinkCells<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// The actions of the link and the link, which lie in the face's row, dropped there as these
    /// parts go, after the session, which holds a reference to them. A holder of the place reads
    /// the link's facts off it (`WireParts::link`); a send reads the link through the face's gate,
    /// and the parts go only with the place free of every send.
    placed: PlacedActions<L, C, Abi>,
    /// What wakes the reader that waits on the link (`Session::link_reader`).
    #[cfg(feature = "threads")]
    reader: Option<core::task::Waker>,
}

/// The session of a link placed in a face's row: its actions, with the link's state, and the
/// session's kernel they hold.
pub(super) type RowSession<L, C, Abi> =
    wz_runtime_coop::transport::RowSessionOf<FaceRec<C, L, Abi>>;

/// The place in a face's row its link's session lies in while the link is placed (`RowSession`),
/// and the place of the gates of the row's peer (`PeerRow::common`), written with the row.
/// Written by the placing (`Session::place_link_session`, `PumpPlace::session`) and dropped by
/// the parts that hold the link's session as they go (`PlacedActions`). Every other holder of the
/// actions (the pump and its binding, the records, the parts' session, the record's count) reaches them, and
/// the kernel through them, by a reference that counts nothing (`CoopActions`), let go of before
/// the parts are.
pub(super) struct RowRoom<V>(core::cell::UnsafeCell<MaybeUninit<V>>);

// SAFETY: a room of a face's row holds a link's session only from a placing to the drop of the
// parts made with it, and is reached only through the references the placing made on the
// actions, held under the holds a counted cell's handles on them were held under (the face's read
// slot, its send place, the session's lock); the actions and the kernel are of the session's lock
// kind (`SessionLock`), as they were in their cell of the session's table, which every thread that
// holds one of those reached. The room of the row's gates holds words of that kind
// (`LinkWord`): the target's atomic word wherever a thread but the program's reaches them
// (`crate::form::UnderCoreLock`'s and `UnderFaceLocks`' holders), a cell only in the form of
// one thread (no `threads`), whose every reader and writer of them is that thread. The room of the
// Query a walk leaves is reached under the row's read slot alone (`RowBody::ask_room`).
unsafe impl<V> Send for RowRoom<V> {}
// SAFETY: as `Send`.
unsafe impl<V> Sync for RowRoom<V> {}

impl<V> RowRoom<V> {
    /// The place the value is written in.
    fn place(&self) -> NonNull<V> {
        self.room().cast()
    }

    /// The place, as written or not.
    fn room(&self) -> NonNull<MaybeUninit<V>> {
        // SAFETY: a cell's pointer is never null.
        unsafe { NonNull::new_unchecked(self.0.get()) }
    }
}

/// What ends a face's row: the room of the link placed in it, and past it the room the row's walks
/// leave a Query in (`AskPlace`), as declared (`repr(C)`): last, so an open writes no page for a
/// room a link's first Query writes first.
#[repr(C)]
pub(super) struct RowBody<B> {
    link: RowRoom<B>,
    /// The Query a walk of the row's link or group left last, reached under the row's read slot
    /// alone (`RowBody::ask_room`).
    #[cfg(feature = "queryable")]
    asked: RowRoom<AskRoom>,
}

#[cfg(feature = "queryable")]
impl<B> RowBody<B> {
    /// The room a walk of the row leaves a Query in: one for each row, reached by the holder of the
    /// row's read slot alone, so no two walks ever leave theirs in one.
    #[inline(always)]
    fn ask_room(&self) -> NonNull<AskRoom> {
        self.asked.place()
    }
}

/// The parts' hold of the session their link placed in the face's row: dropped there as the parts
/// are, the actions first, on whichever thread drops them, and, with `threads`, the row's word
/// that says they are placed (`DirectFace::actions_placed`) cleared after them, which a placement
/// holds to be clear once it let the last link's parts go under its hold of the place.
struct PlacedActions<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// The row the session lies in, which names, where a link joins a face, the row whose kernel
    /// the actions hold (`DirectFace::kernel_row`): its own, or a face's its link joined.
    row: NonNull<DirectFace<L, C, Abi>>,
    /// The link in the row's place, with the face's gate on it: dropped after the actions, and,
    /// with `threads`, before the row's word that says they are placed is cleared, so a placement
    /// that finds the word clear finds the row's place free too.
    link: ManuallyDrop<LinkCellOf<L>>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    PlacedActions<L, C, Abi>
{
    /// The hold of the actions the placing of `face`'s link wrote in its row, and of `link`, the
    /// link in the row's place, marked placed until the hold goes; the link's queries are answered
    /// under `generation` (`DirectWords::generation`).
    fn of(
        face: &DirectFace<L, C, Abi>,
        link: LinkCellOf<L>,
        #[cfg(feature = "queryable")] generation: u64,
    ) -> Self {
        #[cfg(feature = "threads")]
        face.words.actions_placed.store(true, Ordering::Release);
        #[cfg(feature = "queryable")]
        face.words.generation.store(generation, Ordering::Relaxed);
        // The link holds the kernel the placing wrote in its own row, until it joins a face.
        #[cfg(wz_face_joins)]
        {
            face.words.kernel_holds.store(1, Ordering::Release);
            face.words
                .kernel_of
                .store(core::ptr::null_mut(), Ordering::Release);
            face.words.carried.store(false, Ordering::Release);
            #[cfg(wz_joins_apart)]
            face.words.close_left.store(false, Ordering::Release);
        }
        Self {
            row: NonNull::from(face),
            link: ManuallyDrop::new(link),
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> Drop
    for PlacedActions<L, C, Abi>
{
    fn drop(&mut self) {
        // SAFETY: the row lies in the table for the engine's life (`DirectFace::init_at`).
        let row = unsafe { self.row.as_ref() };
        // SAFETY: the room holds the session the placing wrote, which nothing but this hold
        // drops; the parts' session, the one holder of a reference to it left, went before this
        // (`DirectParts`' fields), the pump and the records before the parts
        // (`DirectFace::drop_link`), and the record's count before the link was let go of.
        #[cfg(not(wz_face_joins))]
        unsafe {
            core::ptr::drop_in_place(row.session.place().as_ptr())
        };
        // The kernel the actions hold is the face's they joined, held by every link of the face:
        // the last link of it to go drops it.
        #[cfg(wz_face_joins)]
        {
            let holder = row.kernel_row();
            // SAFETY: as above: the actions go first, and with them this link's hold of the
            // kernel, the one this hold took or the join moved to the face's row.
            unsafe {
                RowSession::<L, C, Abi>::drop_cell(row.session.place());
                holder.release_kernel();
            }
            row.words
                .kernel_of
                .store(core::ptr::null_mut(), Ordering::Release);
        }
        // SAFETY: dropped once, here, after the actions that reached it; the gate retires before
        // the link goes.
        unsafe { ManuallyDrop::drop(&mut self.link) };
        #[cfg(feature = "threads")]
        row.words.actions_placed.store(false, Ordering::Release);
    }
}

// SAFETY: the handles on cells of the link that the parts hold (the session's actions and the link's
// place in the row, `PlacedActions::link`, whose facts a holder reads off it) are made by the link's making (`Session::place_link_session`), under
// the session's lock with the read's slot held, and dropped under a hold of the place, by the read
// with its slot held (`DirectFace::drop_link`) or by the send that held the place as the read let
// the link go, as it lets go (`FaceSite::empty_or_next`): the
// session's record of the face holds a handle on the place, none on the parts, and a send reaches
// them only through a hold of the place; the one handle the record keeps on a cell of the link
// (`resource-snapshot`, the actions', `KernelCount`) is made and dropped under the session's lock.
// The receive part's handles on the same cells (the pump's link, the records' actions) are made
// and dropped by the read alone, under its slot; the cells they share are reached through the
// link's own cells, of the session's lock kind. Nothing of the parts is bound to a thread, and
// their place is reached by one thread at a time: the one of the session's form (`DirectOwner`),
// or, with `threads`, the holder of the place's own lock (`DirectLock`); a change of the place
// a look at the life could not make under the session's lock is that holder's, made under its
// hold. The parts' hold of the actions the link placed in the face's row
// (`PlacedActions`) names the row's room and, with `threads`, an atomic of the row, both of which
// outlive the parts; its drop drops the actions there and stores to the atomic on whichever thread
// drops the parts, the actions being of the session's lock kind as in their cell they were.
// A group's row holds the group's send part in the session's stead (`RowTx::Group`): a handle on the
// actions of the group's link, placed in the row as any link's are (`place_group_link`), and one on
// the group's row of the table of groups, which outlives every row of the face table. The other
// handle on those actions lies in the place of the group's session, which the read alone reaches
// under its slot and lets go of before the parts (`DirectRowOwn::drop_join`).
// A holder of the place reaches the parts by a plain borrow: their fields are this module's, its
// makers (`Session::place_link_session`, `place_group_link`) take what the link's making made, and
// what a holder reads of them (the send part, the link's session and facts) is lent by reference,
// so no handle on a cell of the link leaves them through the borrow and none comes in.
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> FaceParts
    for DirectParts<L, C, Abi>
{
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> WireParts
    for DirectParts<L, C, Abi>
{
    type Session = LinkSessionOf<C, L>;

    #[cfg(any(wz_runtime_resource_snapshot, feature = "link-facts"))]
    type Count = KernelCount<C, SinkOf<L>>;

    fn link(&self) -> Option<LentLink<'_, LinkSessionOf<C, L>>> {
        Some(LentLink {
            session: self.tx.wire()?,
            facts: self.link.as_ref()?.placed.link.facts(),
        })
    }

    #[cfg(feature = "threads")]
    fn reader(&self) -> Option<&core::task::Waker> {
        self.link.as_ref()?.reader.as_ref()
    }

    // A read that answers a peer's Interest past a held place, or whose placing of a link finds it
    // held (`Session::leave_placing`), asks to be woken; a build that does neither carries no
    // tell.
    #[cfg(wz_place_waits)]
    const TELLS_READER: bool = true;

    #[cfg(wz_send_lock)]
    const UNDER_SEND_LOCK: bool = true;
}

/// What the session's record of the one link keeps of what the link's session counts: a handle on
/// the link's actions, whose kernel, beside them in their cell, holds the meter its receive path
/// counts into (`resource-snapshot`, where the runtime asks it, whichever crate of the graph turned
/// it on), and whose link's transmit half counts the frames it did not
/// write (`link-facts`), apart from the place of the link's parts, so the record reads and retires
/// the link, and a program asks what it lost, with no lend of that place.
/// Made with the link's session, before it goes into its place, and dropped with the record's
/// handle on the place, both under the session's lock; the record's life follows no rule of the
/// read's slot, so the handle counts, and the actions' cell is given back once the parts' handles
/// go too.
#[cfg(any(wz_runtime_resource_snapshot, feature = "link-facts"))]
pub(super) struct KernelCount<C: ClockSource + 'static, D: ?Sized + DynSink>(LinkHandle<C, D>);

/// What a link's transmit half counted lost, read at once.
#[cfg(feature = "link-facts")]
pub(super) fn link_loss<R: wz_session_core::link::SessionRuntime>(
    tx: &wz_session_core::transport_tx::LinkTx<R>,
) -> wz_runtime_coop::faces::LinkLoss {
    wz_runtime_coop::faces::LinkLoss {
        frames: tx.lost_frames(),
        messages_this_life: tx.messages_lost_this_life(),
        #[cfg(feature = "link-loss-detail")]
        framed_data_this_life: tx.framed_data_lost_this_life(),
    }
}

#[cfg(any(wz_runtime_resource_snapshot, feature = "link-facts"))]
impl<C: ClockSource + 'static, D: ?Sized + DynSink> MessageCount for KernelCount<C, D> {
    #[cfg(wz_runtime_resource_snapshot)]
    fn reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        self.0.core.rx_intervals.reading()
    }

    #[cfg(feature = "link-facts")]
    fn loss(&self) -> wz_runtime_coop::faces::LinkLoss {
        link_loss(&self.0.link.tx)
    }

    // Asked where the runtime keeps each link's totals, whichever crate of the graph turned
    // the runtime's on.
    #[cfg(wz_runtime_lifetime_counts)]
    fn stats(&self) -> wz_session_core::stats::TransportStatsReport {
        self.0.stats_report()
    }
}

/// A send writes the link's session, through a hold of its place.
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> SendParts
    for DirectParts<L, C, Abi>
{
    type Tx = RowSend<L, C>;

    fn tx(&mut self) -> &mut RowSend<L, C> {
        &mut self.tx
    }
}

/// Whether the dial role's life settled with no link of its own
/// (`UnicastLink::open_settled`): past its open's first walk, where the session goes on without
/// it, or standing by because another face holds its node, which a link the open's port took from
/// that node makes so before the dial's handshake ends. What an open that listens returns at,
/// whether the open's own look or a read's came to it; a link up is returned at once it stands
/// (`Session::look`).
#[cfg(feature = "listen")]
#[inline(always)]
fn settled_without_link(life: &wz_session_core::link_life::UnicastLink) -> bool {
    life.open_settled() && life.phase() != LinkPhase::Up
}

/// What each step of the pump of the row `read` reads is handed: `None` while no pump is written.
#[inline(always)]
fn records_of<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    read: &RowRead<L, C, Abi>,
) -> Option<&LinkRecords<C, SinkOf<L>, Abi>> {
    read.beside().link()
}

/// Whether the link of the row `read` carries datagrams and no stream, as zenoh-pico tells a link's
/// flow; `false` while no pump is written.
fn carries_datagrams<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    read: &RowRead<L, C, Abi>,
) -> bool {
    records_of(read)
        .and_then(|records| records.actions.link_kind())
        .is_some_and(|kind| !kind.is_streamed())
}

/// The pump of the row `read`, `None` while none is written.
#[inline(always)]
fn pump_of<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    read: &RowRead<L, C, Abi>,
) -> Option<&DirectRecord<L, C, Abi>> {
    records_of(read)?;
    // SAFETY: the records are held exactly while the pump is written in its place
    // (`Session::place_link_session`, `drop_receive`).
    Some(unsafe { read.rx().link() })
}

/// Whether the session of the link the row `read` holds stands: its handshake completed and no
/// Close, of either end, left it since, whatever the link still drains. Read off the read's own
/// handle on its actions, so a look lends nothing of the face's send place. `false` while no pump
/// is written.
#[inline(always)]
fn stands_of<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    read: &RowRead<L, C, Abi>,
) -> bool {
    records_of(read).is_some_and(|records| records.actions.is_established())
}

/// Why the link's session ended, read off the read's own handle on its actions as
/// [`stands_of`] reads the session; unstated while no pump is written or nothing was told.
#[inline(always)]
fn end_cause_of<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    read: &RowRead<L, C, Abi>,
) -> wz_session_core::link::LinkCause {
    records_of(read).map_or(wz_session_core::link::LinkCause::UNSTATED, |records| {
        records.actions.end_cause()
    })
}

/// Whether the link's session closed its transport whole, read off the read's own handle on its
/// actions as [`end_cause_of`] reads why it ended; `false` while no pump is written. A build
/// that does not tell the two ends apart reads nothing: every departure there is a lost link's.
#[cfg(feature = "transport-closed-whole")]
#[inline(always)]
fn closed_whole_of<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    read: &RowRead<L, C, Abi>,
) -> bool {
    records_of(read).is_some_and(|records| records.actions.closed_whole())
}

/// [`closed_whole_of`] in a build that does not tell a transport closed whole from one lost with
/// its link: not, with nothing read.
#[cfg(not(feature = "transport-closed-whole"))]
#[inline(always)]
fn closed_whole_of<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    _read: &RowRead<L, C, Abi>,
) -> bool {
    false
}

/// Drop the pump of the row `read`, when one is written, and what its steps are handed, the link
/// retired first. The row's words are left as they stand: what holds the slot as the row goes has
/// no wait to end.
// Out of line: an engine's drop and a link's drop each let go of a row's pump, and each inlined
// carried the retire and the records' drop of its own.
#[inline(never)]
fn drop_receive<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    read: &mut RowRead<L, C, Abi>,
) {
    // Every send that resolves the link from here on finds none, a send that holds the place
    // now among them, before anything of the link goes.
    let (rx, records) = read.parts_mut();
    if let Some(placed) = rx.placed.take() {
        placed.retire();
    }
    if records.link().is_some() {
        records.let_go();
        // SAFETY: the records are held exactly while the pump is written in its place
        // (`Session::place_link_session`), and no step of it is under way: a step holds
        // the slot borrowed, as this does.
        unsafe { rx.drop_link() };
    }
}

/// Hold the row `read` to a pump gone before its facts say it holds no link: a wait passes such a
/// row over (`Session::face_entries`), so a pump still written would leave its link's input, or its
/// close, until other input came. A debug build's alone.
#[inline(always)]
fn holds_no_pump<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    read: &RowRead<L, C, Abi>,
) {
    debug_assert!(
        records_of(read).is_none(),
        "a row's facts say it holds no link only once its pump is gone"
    );
}

/// Let go of the group the row `read` holds, with the records its join's walks handed out: its
/// session, which a leave's walk ended (`Session::leave_group_row`) or which ended before, and
/// its transport go, and the row's word is taken back. The pump goes before the session's state,
/// which owns what it reads (`Session::let_groups_go`).
#[cfg(feature = "group")]
fn let_group_go<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    read: &mut RowRead<L, C, Abi>,
) {
    let (rx, records) = read.parts_mut();
    if let Some(mut pump) = rx.take_group() {
        pump.let_go();
        records.let_go();
    }
}

/// What the engine's other parts ask of a face's row: the acts of the row's read slot, its send
/// place and its words, which the row lays out (`PeerLocked`). Built where one of its acts is.
#[cfg(any(
    all(feature = "link-times", wz_send_waits, not(wz_one_link)),
    all(wz_face_joins, feature = "connectivity"),
    feature = "group",
    feature = "router",
    wz_plans,
    wz_request_places,
    all(
        any(wz_send_waits, wz_in_place),
        all(wz_send_lock, any(wz_send_legs, feature = "queryable"))
    ),
    all(wz_owes_answers, wz_send_legs, wz_send_lock),
    all(not(wz_told_at_once), test)
))]
pub(super) trait DirectRow<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    #[cfg(all(feature = "link-times", wz_send_waits, not(wz_one_link)))]
    fn stated_send_wait_us(&self) -> Option<u64>;

    #[cfg(all(feature = "link-times", wz_send_waits, not(wz_one_link)))]
    fn stated_no_progress_us(&self) -> Option<u64>;

    #[cfg(wz_face_joins)]
    #[cfg(feature = "connectivity")]
    unsafe fn joined_links_of<U>(
        &self,
        read: impl FnOnce(&LinkActions<C, SinkOf<L>>) -> U,
    ) -> Option<U>;

    #[cfg(feature = "group")]
    fn group_place<'h>(&'h self, key: PlaceKey<'h>) -> Option<GroupRowHold<'h, L, C, Abi>>;

    #[cfg(all(
        any(wz_send_waits, wz_in_place),
        any(
            feature = "router",
            all(wz_send_lock, any(wz_send_legs, feature = "queryable")),
            wz_plans,
            wz_request_places
        )
    ))]
    fn lend_actions<U>(&self, f: impl FnOnce(&LinkHandle<C, SinkOf<L>>) -> U) -> Option<U>;

    #[cfg(feature = "router")]
    fn row(&self) -> usize;

    #[cfg(all(feature = "router", feature = "group"))]
    fn relay_to_group(&self, send: &wz_session_core::owned_send::OwnedSend) -> bool;

    #[cfg(any(wz_plans, wz_request_places))]
    fn try_lend_actions<U>(&self, f: impl FnOnce(&LinkHandle<C, SinkOf<L>>) -> U) -> Lend<U>;

    #[cfg(all(wz_owes_answers, wz_send_legs, wz_send_lock))]
    fn owes_answers(&self) -> bool;

    #[cfg(all(not(wz_told_at_once), any(wz_plans, feature = "gossip", test)))]
    fn owes_told(&self) -> bool;

    #[cfg(feature = "router")]
    fn routed(&self) -> &AtomicBool;

    #[cfg(feature = "router")]
    fn gated(&self) -> &AtomicBool;

    #[cfg(all(feature = "router", wz_face_joins))]
    fn routed_joined(&self) -> &AtomicBool;

    #[cfg(all(feature = "router", wz_face_joins))]
    fn joined_face(&self) -> Option<&Self>;

    #[cfg(all(feature = "router", wz_router_resource_snapshot))]
    fn keep_reading(&self, reading: wz_session_core::resource_snapshot::BuildMessageReading);

    #[cfg(all(feature = "router", wz_router_resource_snapshot))]
    fn kept_reading(&self) -> Option<wz_session_core::resource_snapshot::BuildMessageReading>;

    #[cfg(all(feature = "router", wz_router_resource_snapshot))]
    fn forget_reading(&self);
}

#[cfg(any(
    all(feature = "link-times", wz_send_waits, not(wz_one_link)),
    all(wz_face_joins, feature = "connectivity"),
    feature = "group",
    feature = "router",
    wz_plans,
    wz_request_places,
    all(
        any(wz_send_waits, wz_in_place),
        all(wz_send_lock, any(wz_send_legs, feature = "queryable"))
    ),
    all(wz_owes_answers, wz_send_legs, wz_send_lock),
    all(not(wz_told_at_once), test)
))]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> DirectRow<L, C, Abi>
    for DirectFace<L, C, Abi>
{
    // What the holder of a face's read slot does to the row's link, the row's read column `read`
    // the slot it holds: each writes the row's words, which the holder reaches as it reaches the slot.

    /// How long, in microseconds, a message that may not be dropped waits for room on the row's
    /// link, where one is stated for it ([`Self::tell_facts`]), read with no take of its place;
    /// `None` for the session's and for a group's row, whose own send reads its wait.
    #[cfg(all(feature = "link-times", wz_send_waits, not(wz_one_link)))]
    fn stated_send_wait_us(&self) -> Option<u64> {
        let wait_ms = self.site.facts().send_wait_ms()?;
        Some(wait_ms.saturating_mul(1_000))
    }

    /// How long, in microseconds, a message that may not be dropped waits on the row's link with
    /// nothing of it going out, where one is stated for it ([`Self::tell_facts`]), read as
    /// [`Self::stated_send_wait_us`] is; `None` for the session's.
    #[cfg(all(feature = "link-times", wz_send_waits, not(wz_one_link)))]
    fn stated_no_progress_us(&self) -> Option<u64> {
        self.site.facts().no_progress_us()
    }

    // The kernel a face's links share (`wz_face_joins`).

    /// What `read` reads of the actions of the face this row holds where its links are not its own
    /// alone: a link of another row joined it, or its own was lost under joined ones and the face
    /// goes on over them (`Self::carry_over`). The actions name each link of the face, its own
    /// first while it holds it. `None` for a face of its own link alone, which the row its facts
    /// keep tells whole.
    ///
    /// # Safety
    /// The row holds a face that stands, read under the session's lock: its parts, the actions
    /// among them, go only after its record let go of its wire under that lock
    /// (`Self::drop_recorded_link`).
    #[cfg(wz_face_joins)]
    #[cfg(feature = "connectivity")]
    unsafe fn joined_links_of<U>(
        &self,
        read: impl FnOnce(&LinkActions<C, SinkOf<L>>) -> U,
    ) -> Option<U> {
        if self.words.joined_links.load(Ordering::Acquire) == 0
            && !self.words.carried.load(Ordering::Acquire)
        {
            return None;
        }
        // SAFETY: the caller's contract: a face that stands holds the actions its placing wrote.
        Some(read(unsafe { self.placed_actions() }))
    }

    /// Hold the group's row's send place, waiting for whatever holds it now: `None` while the
    /// place holds no parts. Taken before the session's lock, as every send on the row takes them,
    /// and in the one-lock form under it.
    #[cfg(feature = "group")]
    fn group_place<'h>(&'h self, key: PlaceKey<'h>) -> Option<GroupRowHold<'h, L, C, Abi>> {
        let send = self.site.hold_send_under(key)?;
        Some(GroupRowHold::of(send))
    }

    /// `f` on the actions of the face's link, the send place waited for, what the lend left owed
    /// on the link told to the place as it lets go; `None` while the place holds no link.
    // A router's messages to a face, and a put's legs written after the take that decided them where
    // the faces share the session's send lock (`Session::legs_after_take`), reach the face's link
    // with its place waited for, as are what a plan's decision left a face owed and a get's request
    // written after its take to a face with a place of its own (`Session::own_after_take`).
    #[cfg(all(
        any(wz_send_waits, wz_in_place),
        any(
            feature = "router",
            all(wz_send_lock, any(wz_send_legs, feature = "queryable")),
            wz_plans,
            wz_request_places
        )
    ))]
    fn lend_actions<U>(&self, f: impl FnOnce(&LinkHandle<C, SinkOf<L>>) -> U) -> Option<U> {
        let site = &self.site;
        site.lend(|parts| {
            #[cfg(wz_runtime_link_owes)]
            let mark = site.facts().write_mark();
            let lent = parts.tx.wire().map(|wire| f(&wire.actions));
            #[cfg(wz_runtime_link_owes)]
            site.tell_written(mark, parts);
            lent
        })
        .flatten()
    }

    /// The face's row in the session's table of faces.
    #[cfg(feature = "router")]
    fn row(&self) -> usize {
        self.at()
    }

    // A group's row as the engine's router reaches it (`router_role::CoopHost::group_push`).

    /// Send `send`, what the router routes to the group whose row this is, through the group's
    /// send part with the row's send place waited for, as the session's own put on the group
    /// waits for it (`Session::group_leg`): whether the group took it. `false` while the place
    /// holds no group's send part, before the group's first join is seated.
    #[cfg(all(feature = "router", feature = "group"))]
    fn relay_to_group(&self, send: &wz_session_core::owned_send::OwnedSend) -> bool {
        self.site
            .lend(|parts| parts.tx.group().is_some_and(|group| group.relay(send)))
            .unwrap_or(false)
    }

    /// [`Self::lend_actions`] that waits for nothing: [`Lend::Held`] while another holder has the
    /// place, [`Lend::Empty`] while it holds no link.
    #[cfg(any(wz_plans, wz_request_places))]
    fn try_lend_actions<U>(&self, f: impl FnOnce(&LinkHandle<C, SinkOf<L>>) -> U) -> Lend<U> {
        let site = &self.site;
        let lent = site.try_lend(|parts| {
            #[cfg(wz_runtime_link_owes)]
            let mark = site.facts().write_mark();
            let lent = parts.tx.wire().map(|wire| f(&wire.actions));
            #[cfg(wz_runtime_link_owes)]
            site.tell_written(mark, parts);
            lent
        });
        match lent {
            Lend::Lent(Some(answer)) => Lend::Lent(answer),
            Lend::Lent(None) | Lend::Empty => Lend::Empty,
            Lend::Held => Lend::Held,
        }
    }

    /// Whether the face's link is owed answers it had no room for (`owed::OwesMark::owes`), read
    /// with no lock.
    #[cfg(all(wz_owes_answers, wz_send_legs, wz_send_lock))]
    #[inline(always)]
    fn owes_answers(&self) -> bool {
        self.words.owes.owes()
    }

    /// Whether the face is owed changes of the declarations its link had no room for
    /// (`owed::OwesMark::owes_told`), read with no lock.
    ///
    /// Its readers: a plan's write (`told_owes`) and the tests that hold the face's word to the
    /// session's marks, and a send that found no room on a face (`Session::tell_lists`). A build
    /// of one lock has no other: its sends read what each face is owed under the session's lock.
    #[cfg(all(not(wz_told_at_once), any(wz_plans, feature = "gossip", test)))]
    #[inline(always)]
    fn owes_told(&self) -> bool {
        self.words.owes.owes_told()
    }

    /// Whether the engine's router holds the face's link (`Self::routed`), written by the holder
    /// of the face's read slot alone.
    #[cfg(feature = "router")]
    fn routed(&self) -> &AtomicBool {
        &self.words.routed
    }

    /// Whether the engine's router does not read the face now (`Self::gated`), written by the
    /// engine's gate of it alone (`Session::gate_face`).
    #[cfg(feature = "router")]
    fn gated(&self) -> &AtomicBool {
        &self.words.gated
    }

    /// Whether the engine's router holds the row's link as the face's it joined
    /// (`Self::routed_joined`), written by the holder of the row's read slot alone.
    #[cfg(all(feature = "router", wz_face_joins))]
    fn routed_joined(&self) -> &AtomicBool {
        &self.words.routed_joined
    }

    /// The face whose kernel this row's link joined, which the router reads the link as; `None`
    /// for a row whose link is its face's own.
    #[cfg(all(feature = "router", wz_face_joins))]
    fn joined_face(&self) -> Option<&Self> {
        self.joined().then(|| self.kernel_row())
    }

    /// Keep `reading`, what the row's link counted, as the look that lost it lets go of it
    /// (`Self::last_reading`).
    #[cfg(all(feature = "router", wz_router_resource_snapshot))]
    fn keep_reading(&self, reading: wz_session_core::resource_snapshot::BuildMessageReading) {
        *self.kept_reading_slot() = Some(reading);
    }

    /// What the row's last link counted, kept as the look that lost it let go of it, `None` while
    /// the router holds the row's link or none was kept.
    #[cfg(all(feature = "router", wz_router_resource_snapshot))]
    fn kept_reading(&self) -> Option<wz_session_core::resource_snapshot::BuildMessageReading> {
        self.kept_reading_slot().clone()
    }

    /// Forget what the row's last link counted, as the router is handed its next.
    #[cfg(all(feature = "router", wz_router_resource_snapshot))]
    fn forget_reading(&self) {
        *self.kept_reading_slot() = None;
    }
}

/// The acts of a face's row that only this module's reads and sends take.
trait DirectRowOwn<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    fn tell_facts(
        &self,
        read: &RowRead<L, C, Abi>,
        #[cfg(wz_runtime_link_owes)] mark: WriteMark,
        holds_input: bool,
        left: &DebtsLeft,
        stands: bool,
    ) -> ReadTurn;

    fn drop_pump(&self, read: &mut RowRead<L, C, Abi>);

    fn drop_link(
        &self,
        read: &mut RowRead<L, C, Abi>,
        key: PlaceKey<'_>,
        #[cfg(wz_place_waits)] placing: Option<&mut DirectPlacing<'_, L, C, Abi>>,
    );

    fn drop_recorded_link(
        &self,
        session: &EngineState<L, C, Abi>,
        read: &mut RowRead<L, C, Abi>,
        #[cfg(wz_place_waits)] placing: Option<&mut DirectPlacing<'_, L, C, Abi>>,
    );

    #[cfg(wz_joins_apart)]
    fn forget_link(&self, read: &RowRead<L, C, Abi>);

    fn let_go(&self, read: &mut RowRead<L, C, Abi>, key: PlaceKey<'_>);

    #[cfg(feature = "listen")]
    fn clear(&self, read: &mut RowRead<L, C, Abi>, key: PlaceKey<'_>);

    #[cfg(wz_face_joins)]
    fn kernel_row(&self) -> &Self;

    #[cfg(all(wz_joins_apart, any(wz_plans, wz_face_places, wz_send_lock)))]
    fn hold_face(&self, waits: bool) -> Lend<DirectPlacing<'_, L, C, Abi>>;

    #[cfg(wz_face_joins)]
    fn joined(&self) -> bool;

    #[cfg(wz_face_joins)]
    fn carry_over(
        &self,
        slot: &mut RowRead<L, C, Abi>,
        #[cfg(wz_joins_apart)] placed: bool,
    ) -> bool;

    #[cfg(wz_face_joins)]
    fn goes_on_joined(&self, slot: &RowRead<L, C, Abi>) -> bool;

    #[cfg(wz_face_joins)]
    unsafe fn release_kernel(&self);

    #[cfg(any(wz_face_joins, all(feature = "gossip", not(wz_told_at_once))))]
    unsafe fn placed_actions(&self) -> &LinkActions<C, SinkOf<L>>;

    #[cfg(feature = "group")]
    fn try_group_place<'h>(&'h self, key: PlaceKey<'h>) -> Option<GroupRowHold<'h, L, C, Abi>>;

    #[cfg(feature = "group")]
    fn drop_join(
        &self,
        read: &mut RowRead<L, C, Abi>,
        key: PlaceKey<'_>,
        #[cfg(wz_place_waits)] placing: Option<&mut DirectPlacing<'_, L, C, Abi>>,
    );

    fn at(&self) -> usize;

    fn hold_slot(&self) -> HeldSlot<'_, L, C, Abi>;

    #[cfg(all(feature = "router", wz_router_resource_snapshot))]
    fn kept_reading_slot(
        &self,
    ) -> wz_host_sync::MutexGuard<'_, Option<wz_session_core::resource_snapshot::BuildMessageReading>>;

    #[cfg(any(
        wz_leaders,
        all(
            test,
            feature = "std",
            any(
                all(feature = "group", feature = "app-transport"),
                all(feature = "listen", feature = "reassembly-router")
            )
        )
    ))]
    fn try_slot(&self) -> Option<HeldSlot<'_, L, C, Abi>>;

    fn end_handle(&self) -> DirectEnd;
}

impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> DirectRowOwn<L, C, Abi>
    for DirectFace<L, C, Abi>
{
    // What the holder of a face's read slot does to the row's link, the row's read column `read`
    // the slot it holds: each writes the row's words, which the holder reaches as it reaches the slot.

    /// Tell the face's send place what the step of the pump begun at `mark` left of the link,
    /// read off the read's own handles on it (the pump's link and the records' actions), so a
    /// look at the face lends nothing of the place: whether the link owes its stack a write, its
    /// input and its session's state, and, with `listen`, the node it reached, once. The read is
    /// the facts' one teller (`SiteFacts`): it holds the slot. A link whose send half another
    /// holder has leaves the face waiting for that holder (`FaceSite::read_wrote`). `holds_input`:
    /// whether the link holds input to read at once, as the step's walk ended (`Walked::Held`):
    /// the link is not asked again. What the step changed
    /// of what the facts told before (`ReadTurn`): one that established the link's session,
    /// ended it or staged its Close moved it, an event of the face's life.
    /// Nothing while no pump is written. `left`: what the face owes still, and so what its link is
    /// waited on for beside its input. `stands`: the link is established, it owes nothing,
    /// and nothing moved its session since its facts were last told, as its row's marks say
    /// (`Session::walk`), so where the link leaves nothing to tell either, its session is not read.
    fn tell_facts(
        &self,
        read: &RowRead<L, C, Abi>,
        #[cfg(wz_runtime_link_owes)] mark: WriteMark,
        holds_input: bool,
        left: &DebtsLeft,
        stands: bool,
    ) -> ReadTurn {
        let (Some(records), Some(pump)) = (records_of(read), pump_of(read)) else {
            return ReadTurn::default();
        };
        let link = pump.link();
        let facts = self.site.facts();
        let actions = &records.actions;
        // The link's half first, its session's as it stands: read off the session below, unless
        // this step left it so.
        let mut told = ReadFacts::of_link(
            link,
            holds_input,
            ReadFacts::STANDING.established,
            ReadFacts::STANDING.close_word,
        );
        // Input kept for a chain buffer is not read at once until a buffer comes back
        // (`LinkRx::waits_for_chain_buffer`), which the face that gives it back tells the face
        // (`Session::buffer_back`).
        let waits_for_chain = read.rx().waits_for_chain_buffer();
        if waits_for_chain {
            cold_path();
            told.holds_input = false;
            told.waits_for_buffer = true;
        }
        #[cfg(wz_runtime_link_owes)]
        self.site.read_wrote(mark, link, &mut told);
        if stands && told == ReadFacts::STANDING && facts.tells_standing() {
            debug_assert!(
                !left.waits_room
                    && !left.stopped
                    && actions.handshake_completed()
                    && actions.close_reason_word() == ReadFacts::STANDING.close_word,
                "a link whose session moved, or that owes, with no mark of it"
            );
            return ReadTurn::default();
        }
        cold_path();
        // The node a refused handshake's admission was asked about counts as the node its link
        // reached, as the record's own read of it does (`LinkSession::node`). Told before the
        // session's state: a reader that finds the handshake over (another thread's look at the
        // face's life) finds the node and the link's direction told with it, which the judging of
        // a second link to the node reads (`LinkSupervisor::read_face`).
        #[cfg(feature = "listen")]
        if !facts.has_node() {
            if let Some(node) = actions
                .peer_session_zid()
                .or_else(|| actions.link_admission_node())
            {
                facts.tell_node(&node, !actions.link_accepted());
                // Told with the node, before the link is told established: the judge of a second
                // link to the node reads both.
                #[cfg(feature = "link-settings")]
                facts.tell_crossing(actions.stated_crossing());
            }
        }
        told.established = actions.handshake_completed();
        told.close_word = actions.close_reason_word();
        // Read only where the build may take a peer's Close as final: elsewhere no life asks it.
        told.peer_closed = wz_session_core::link_life::PEER_CLOSE_MAY_BE_FINAL
            && actions.handshake_loss()
                == wz_session_core::transport_refusal::HandshakeLoss::ClosedByPeer;
        if left.waits_room {
            told.waits_for_room = true;
        }
        #[cfg(wz_place_waits)]
        if left.waits_holder {
            told.waits_for_place = true;
        }
        if left.stopped {
            told.holds_input = false;
            told.reads_stopped = true;
        }
        let step = facts.step(told);
        if step.is_change() {
            // Told before the link is told established, which a judge of a second link to the node
            // reads first (`LinkSupervisor::read_node`).
            #[cfg(wz_face_joins)]
            if step.establishes() && actions.multilink_negotiated() {
                facts.tell_joins();
            }
            // Told before the link is told established, which a send to it reads first.
            #[cfg(feature = "link-times")]
            if step.establishes() {
                facts.tell_send_wait(actions.stated_send_wait_us().map(|wait_us| wait_us / 1_000));
                facts.tell_no_progress(actions.stated_no_progress_us());
            }
            facts.tell_step(step);
        }
        // A buffer given back between the look above and the word told found no wait to mark: the
        // read looks again once its word is told.
        if waits_for_chain && !read.rx().waits_for_chain_buffer() {
            facts.buffer_back();
        }
        step
    }

    /// Drop the pump, when one is written, and what its steps are handed: its deadlines go with
    /// it. The wire stays, for the session's record of the link to close.
    fn drop_pump(&self, read: &mut RowRead<L, C, Abi>) {
        drop_receive(read);
        // No pump reads the link's input from here on, so no wait names it: a face carried over
        // its joined links, or an engine's drop, leaves the wire placed past its pump.
        holds_no_pump(read);
        self.site.facts().end_wait();
        // A deadline of the pump left behind would have each read's wait end at once while no
        // pump is stepped to move it on.
        self.words.read.due.pump.clear();
        // The lend of the row's due word ends with the link: whatever still holds the link's
        // halves writes the word no more. Under the slot, which the row's link is stepped under,
        // and in the confined form under the session's lock, as every reach of a link's values is.
        #[cfg(any(feature = "listen", feature = "group"))]
        wz_session_core::due_word::end_lend(&self.words.due_word.0);
    }

    /// Drop the link whole, as the session's record of the link goes: its pump, then its wire in
    /// the face's send place, under `placing` where the caller holds the place for a placing (a
    /// build of threads, where a send of another thread may hold it), else at once where the place
    /// is free and by the holder as it lets go where it is not (`FaceSite::empty_or_next`), since a
    /// send that holds the place may wait for the session's lock. Never inside a lend of the place. Never inlined: a link goes at its handshake's end,
    /// at its loss, before the next is placed and where the read lets go of it (`Self::let_go`),
    /// and each of those carries a call to one body rather than a copy of the drop of the pump's
    /// and the wire's parts.
    #[inline(never)]
    fn drop_link(
        &self,
        read: &mut RowRead<L, C, Abi>,
        key: PlaceKey<'_>,
        #[cfg(wz_place_waits)] placing: Option<&mut DirectPlacing<'_, L, C, Abi>>,
    ) {
        self.drop_pump(read);
        holds_no_pump(read);
        #[cfg(wz_place_waits)]
        if let Some(placing) = placing {
            placing.empty();
            return;
        }
        self.site.empty_under(key);
    }

    /// Forget what the link was read to be, by the holder of the face's read as the row `read` lets
    /// the link go, its pump dropped.
    #[cfg(wz_joins_apart)]
    fn forget_link(&self, read: &RowRead<L, C, Abi>) {
        holds_no_pump(read);
        self.site.facts().forget_link();
    }

    /// [`Self::drop_link`] where the session's record of the face is at hand: the record let go of
    /// its wire first, so what the link's session counted was retired through the actions before
    /// the parts drop them. A debug build holds every such drop to that order.
    fn drop_recorded_link(
        &self,
        session: &EngineState<L, C, Abi>,
        read: &mut RowRead<L, C, Abi>,
        #[cfg(wz_place_waits)] placing: Option<&mut DirectPlacing<'_, L, C, Abi>>,
    ) {
        debug_assert!(
            session
                .faces
                .face(self.at())
                .is_none_or(|record| record.link.placed().is_none()),
            "a face's link is dropped only once its record holds no wire"
        );
        self.drop_link(
            read,
            PlaceKey::under(session),
            #[cfg(wz_place_waits)]
            placing,
        );
    }

    /// Let go of the link: the link a dial made is let go of, the pump goes, and the face's send
    /// place is emptied, at once or by the send that holds it as it lets go (`Self::drop_link`).
    /// What the row's close left of the link (`Session::close_row`), after its life was closed.
    fn let_go(&self, read: &mut RowRead<L, C, Abi>, key: PlaceKey<'_>) {
        // A link that joined another row's face leaves its parts to their payment, once that face's
        // place was free after the link left the face (`Session::pay_joined`): owed still, or paid
        // and let go of by this row's place's holder.
        #[cfg(wz_joins_apart)]
        if self.joined() {
            self.drop_pump(read);
            // Forgotten here, by the read: the payer of the parts may be another thread.
            self.forget_link(read);
            return;
        }
        self.drop_link(
            read,
            key,
            #[cfg(wz_place_waits)]
            None,
        );
    }

    /// Let go of all the face's link held, its wire in the send place too, as a face taken beside
    /// the dial role's goes with its link: the row is the next taken face's as the open made it.
    #[cfg(feature = "listen")]
    fn clear(&self, read: &mut RowRead<L, C, Abi>, key: PlaceKey<'_>) {
        self.let_go(read, key);
        self.words.read.due.life.clear();
    }

    // The kernel a face's links share (`wz_face_joins`).

    /// The row whose kernel the actions of this row's link hold: its own, or the row of the face
    /// the link joined.
    #[cfg(wz_face_joins)]
    fn kernel_row(&self) -> &Self {
        let joined = self.words.kernel_of.load(Ordering::Acquire);
        // SAFETY: a row named here lies in the table for the engine's life
        // (`DirectFace::init_at`).
        unsafe { joined.as_ref() }.unwrap_or(self)
    }

    /// The send place of the face this row's link joined (`PeerSite::face_site`), held for a write
    /// on the link the caller then makes through the row's own place, the one order the two are
    /// taken in: waited for where `waits`, else tried, [`Lend::Held`] while another holder has it.
    /// [`Lend::Empty`] for a link its own place alone keeps.
    #[cfg(all(wz_joins_apart, any(wz_plans, wz_face_places, wz_send_lock)))]
    fn hold_face(&self, waits: bool) -> Lend<DirectPlacing<'_, L, C, Abi>> {
        match <super::FaceRec<C, L, Abi> as PeerSite>::face_site(self) {
            None => Lend::Empty,
            Some(face) if waits => Lend::Lent(face.hold_for_placing()),
            Some(face) => face.try_hold_for_placing().map_or(Lend::Held, Lend::Lent),
        }
    }

    /// Whether this row's link joined the face of another row.
    #[cfg(wz_face_joins)]
    fn joined(&self) -> bool {
        !self.words.kernel_of.load(Ordering::Acquire).is_null()
    }

    /// Where the pump of this row's own link ended, not asked to, while links of other rows hold
    /// the face's kernel: the link leaves the kernel's links, its pump goes, and the face goes on
    /// over the joined links, as upstream's transport goes on while a link of it is left
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs` @ `if is_last {`). The
    /// face's actions stay where they lie, for its sends. Under the session's lock and the row's
    /// read slot, as every reach of a link's values is. Whether the face went on so now.
    ///
    /// A face whose peer closed the session (a Close of the session, read on any link of the
    /// face: `SessionLinkActions::transport_deleted` of the kernel they share) goes whole and is
    /// not carried, as upstream's receiver deletes the transport on such a Close and removes the
    /// one link only on a Close of the link
    /// (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `if session {`).
    ///
    /// Where the face keeps its send place apart, the look holds that place, `placed`, as the link
    /// leaves the face's links: the face's sends write their batches under it
    /// (`Session::lock_parting`).
    #[cfg(wz_face_joins)]
    fn carry_over(
        &self,
        slot: &mut RowRead<L, C, Abi>,
        #[cfg(wz_joins_apart)] placed: bool,
    ) -> bool {
        let debts = self.words.owes.word();
        if !debts.link_ended()
            || debts.end_asked()
            || self.joined()
            || self.words.joined_links.load(Ordering::Acquire) == 0
        {
            return false;
        }
        if records_of(slot).is_some_and(|records| records.actions.transport_deleted()) {
            return false;
        }
        #[cfg(wz_joins_apart)]
        debug_assert!(
            placed,
            "a face's own link leaves it with the face's place free"
        );
        if let Some(records) = records_of(slot) {
            records.actions.del_link(&records.actions.link);
        }
        self.drop_pump(slot);
        self.words.carried.store(true, Ordering::Release);
        self.words.owes.outlive_link();
        true
    }

    /// Whether this row's face goes on over the links that joined it, its own link ended
    /// ([`Self::carry_over`]) or closing: a face whose transport was closed whole does not.
    #[cfg(wz_face_joins)]
    fn goes_on_joined(&self, slot: &RowRead<L, C, Abi>) -> bool {
        self.words.carried.load(Ordering::Acquire)
            || (self.words.joined_links.load(Ordering::Acquire) != 0
                && records_of(slot).is_some_and(|records| !records.actions.transport_deleted()))
    }

    /// Let go of one hold of the kernel in this row: the last drops it.
    ///
    /// # Safety
    /// The caller held one, and holds no handle on the kernel past this.
    #[cfg(wz_face_joins)]
    unsafe fn release_kernel(&self) {
        if self.words.kernel_holds.fetch_sub(1, Ordering::AcqRel) == 1 {
            // SAFETY: the room holds the kernel its row's placing wrote, which no link holds any
            // more (the caller's contract).
            unsafe { RowSession::<L, C, Abi>::drop_kernel(self.session.place()) };
        }
    }

    /// The actions of the link placed in this row.
    ///
    /// # Safety
    /// The row holds a placed link (`PlacedActions`), which stays placed while the borrow lives.
    #[cfg(any(wz_face_joins, all(feature = "gossip", not(wz_told_at_once))))]
    unsafe fn placed_actions(&self) -> &LinkActions<C, SinkOf<L>> {
        // SAFETY: the caller's contract: the room holds the actions its placing wrote.
        unsafe { RowSession::<L, C, Abi>::actions(self.session.place()) }
    }

    /// [`Self::group_place`] by a try of the place, which waits for nothing: `None` too while
    /// another holder has it.
    #[cfg(feature = "group")]
    fn try_group_place<'h>(&'h self, key: PlaceKey<'h>) -> Option<GroupRowHold<'h, L, C, Abi>> {
        match self.site.try_hold_send_under(key) {
            Lend::Lent(send) => Some(GroupRowHold::of(send)),
            Lend::Empty | Lend::Held => None,
        }
    }

    /// Let go of the join the row holds, its session ended, refused or not answered in time: the
    /// session and the half that receives, then the group's link in the row's send place, under
    /// `placing` as [`Self::drop_link`] drops a link there. Nothing where the row holds none.
    #[cfg(feature = "group")]
    fn drop_join(
        &self,
        read: &mut RowRead<L, C, Abi>,
        key: PlaceKey<'_>,
        #[cfg(wz_place_waits)] placing: Option<&mut DirectPlacing<'_, L, C, Abi>>,
    ) {
        if let Some(pump) = read.rx_mut().pump_mut() {
            pump.drop_join();
        }
        #[cfg(wz_place_waits)]
        if let Some(placing) = placing {
            placing.empty();
            return;
        }
        self.site.empty_under(key);
    }

    /// The face's row in the session's table of faces. The face table's first, a constant, where
    /// the dial role's face is the only face: every look of the face's life and link up in the
    /// table is then made at a place the build knows.
    #[inline(always)]
    fn at(&self) -> usize {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.words.row
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            debug_assert_eq!(
                self.words.row, 0,
                "the dial role's face lies at the table's first row"
            );
            0
        }
    }

    /// The face's read slot, taken in the reader's seat or by the session's drop. Where reads lead
    /// and follow each other a read that stood up may hold it: it is a lock there, the first of a
    /// session's (`HoldRank::ReadSlot`), held until the guard drops and waited for, and a debug
    /// build fails the take before its wait where the calling thread holds the face's send place or
    /// the session's lock. Elsewhere the seat is its guard and nothing is taken; a debug build
    /// takes the lock all the same, as the check that no other holder reaches it.
    #[inline]
    fn hold_slot(&self) -> HeldSlot<'_, L, C, Abi> {
        #[cfg(any(wz_leaders, test, debug_assertions))]
        {
            lock_ranked(&self.slot, HoldRank::ReadSlot)
        }
        #[cfg(not(any(wz_leaders, test, debug_assertions)))]
        // SAFETY: every caller sits in the session's seat or owns the session whole, so no other
        // thread reaches a slot, and the seat's word orders each sitter after the last; and none
        // calls while a slot it was lent lives (`Session::seat_slot`).
        unsafe {
            lend_guarded(&self.slot, HoldRank::ReadSlot)
        }
    }

    #[cfg(all(feature = "router", wz_router_resource_snapshot))]
    fn kept_reading_slot(
        &self,
    ) -> wz_host_sync::MutexGuard<'_, Option<wz_session_core::resource_snapshot::BuildMessageReading>>
    {
        self.words.last_reading.lock()
    }

    /// [`Self::hold_slot`], without waiting: `None` while another holds it, which only a read that
    /// stood up with the face claimed does. Made under any of the session's locks. A session of one
    /// reader has no such read, so its callers hold the slot under the seat; a test asks it there to
    /// see the slot a read lent. Compiled with the reads that lead and the tests that ask it.
    #[cfg(any(
        wz_leaders,
        all(
            test,
            feature = "std",
            any(
                all(feature = "group", feature = "app-transport"),
                all(feature = "listen", feature = "reassembly-router")
            )
        )
    ))]
    #[inline]
    fn try_slot(&self) -> Option<HeldSlot<'_, L, C, Abi>> {
        try_lock_ranked(&self.slot, HoldRank::ReadSlot)
    }

    /// The end of the session of the face's link.
    fn end_handle(&self) -> DirectEnd {
        DirectEnd {
            mark: NonNull::from(&self.words.owes),
        }
    }
}

/// A hold of a face's send place for a placing of a link (`FaceSite::try_hold_for_placing`): the
/// last link's parts let go of and the next link's put in under it. Only where a send
/// of another thread may hold the place: on one thread the placing puts the parts in at once.
#[cfg(wz_place_waits)]
type DirectPlacing<'a, L, C, Abi> = SitePlacing<'a, DirectLock, DirectParts<L, C, Abi>>;

/// The send place of the face a row's link joined, held, beside the row of that face.
#[cfg(wz_joins_apart)]
type JoinedHold<'a, L, C, Abi> = (&'a DirectFace<L, C, Abi>, DirectPlacing<'a, L, C, Abi>);

/// The send places a look at a face's life has the use of (`Session::look_life`), the look's own to
/// let go of once the life is told: what a `DirectIo` lends the life on.
#[cfg(wz_place_waits)]
struct LookPlaces<'a, 'p, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    /// The face's own, for a placing of a link.
    placing: &'a mut Option<DirectPlacing<'p, L, C, Abi>>,
    /// That of the face the row's link joined.
    #[cfg(wz_joins_apart)]
    joined_to: &'a mut Option<JoinedHold<'p, L, C, Abi>>,
}

/// The row a link is placed in (`Session::place_link_session`), as the read that places it
/// holds it: the face, its read slot, where the link's pump is written, and, where a send of
/// another thread may hold the face's send place, the hold of that place, where the link's parts
/// go. Held together from the placing's start to its end, in the order of the locks, the slot
/// before the place.
struct RowPlacing<'a, 'p, L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> {
    face: &'p DirectFace<L, C, Abi>,
    slot: &'a mut RowRead<L, C, Abi>,
    #[cfg(wz_place_waits)]
    placing: &'a mut DirectPlacing<'p, L, C, Abi>,
}

/// The wake of whichever thread waits on the link of the session's face of row `at`
/// (`Session::link_reader`): found as it is woken, since an owner of the pool takes the face and
/// gives it back beside the sends that wake it. It lies in the face's row (`DirectFace::reader`),
/// so it is laid with the row, at the open where the tables take their memory there, and a link
/// placed after the open makes its waker with no memory of its own: the waker is the record's
/// place, cloned and dropped as a pointer is. The session is kept untyped because a row's type
/// does not name the session's clock bound; the waker's functions (`Session::READER_VTABLE`)
/// are those of the one session whose rows hold the record.
///
/// Where a `udp/` port's links share its one socket (`udp-listen`), a read of one link may take
/// another's datagram off it, and the port wakes that link's reader by a waker of the same record
/// (`LinkReader::input_waker`): its wait, on a socket the datagram is no longer on, ends, and it
/// finds the link holding input (`SiteFacts::tell_sorted`).
#[cfg(any(wz_owners, feature = "udp-listen"))]
struct LinkReader {
    /// The session whose rows hold the record, null until its first waker is made: written by
    /// each making, every time with the one session the row belongs to.
    session: crate::atomic::AtomicPtr<()>,
    at: usize,
}

#[cfg(any(wz_owners, feature = "udp-listen"))]
impl LinkReader {
    /// The record of the row `at`, of no session yet.
    const fn new(at: usize) -> Self {
        Self {
            session: crate::atomic::AtomicPtr::new(core::ptr::null_mut()),
            at,
        }
    }

    /// A waker of the record, for `session`, whose rows hold it.
    #[cfg(wz_owners)]
    fn waker<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
        &self,
        session: &Session<L, C, Abi>,
    ) -> core::task::Waker {
        self.waker_of(session, &Session::<L, C, Abi>::READER_VTABLE)
    }

    /// The waker that tells the row its link holds input another link's read sorted for it, and
    /// wakes the reader as [`Self::waker`]'s does, for `session`, whose rows hold the record.
    #[cfg(feature = "udp-listen")]
    fn input_waker<
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    >(
        &self,
        session: &Session<L, C, Abi>,
    ) -> core::task::Waker {
        self.waker_of(session, &Session::<L, C, Abi>::INPUT_VTABLE)
    }

    /// A waker of the record, for `session`, whose rows hold it, that does what `does` says.
    fn waker_of<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
        &self,
        session: &Session<L, C, Abi>,
        does: &'static core::task::RawWakerVTable,
    ) -> core::task::Waker {
        self.session.store(
            core::ptr::from_ref(session).cast_mut().cast(),
            Ordering::Release,
        );
        let raw = core::task::RawWaker::new(core::ptr::from_ref(self).cast(), does);
        // SAFETY: the word is the record's place, which lies in its row for the engine's life
        // (`DirectFace::init_at`), and every function of the table reads it as a record shared
        // across threads, which its atomics and its fixed row make safe: the parts of a face's
        // link (`DirectParts`) and the link itself, in its port's book, alone hold its wakers, and
        // both go before the session does.
        unsafe { core::task::Waker::from_raw(raw) }
    }
}

#[cfg(any(wz_owners, feature = "udp-listen"))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// What a waker of a row's record (`LinkReader`) does with its one word, the record's place:
    /// a clone is the same word, and a drop lets go of nothing, as the record outlives every waker
    /// of it.
    #[cfg(wz_owners)]
    const READER_VTABLE: core::task::RawWakerVTable = core::task::RawWakerVTable::new(
        Self::reader_clone_raw,
        Self::reader_wake_raw,
        Self::reader_wake_raw,
        Self::reader_drop_raw,
    );

    /// What the waker for input sorted for the record's link does (`LinkReader::input_waker`), as
    /// [`Self::READER_VTABLE`] but that its wake tells the row of the input first.
    #[cfg(feature = "udp-listen")]
    const INPUT_VTABLE: core::task::RawWakerVTable = core::task::RawWakerVTable::new(
        Self::input_clone_raw,
        Self::input_wake_raw,
        Self::input_wake_raw,
        Self::reader_drop_raw,
    );

    /// # Safety
    /// `data` is the place of a record a waker was made of for a session of this type
    /// (`LinkReader::waker_of`).
    #[cfg(wz_owners)]
    unsafe fn reader_clone_raw(data: *const ()) -> core::task::RawWaker {
        core::task::RawWaker::new(data, &Self::READER_VTABLE)
    }

    /// # Safety
    /// `data` is the place of a record a waker was made of for a session of this type
    /// (`LinkReader::waker_of`).
    #[cfg(feature = "udp-listen")]
    unsafe fn input_clone_raw(data: *const ()) -> core::task::RawWaker {
        core::task::RawWaker::new(data, &Self::INPUT_VTABLE)
    }

    /// The session and the row of the record at `data`.
    ///
    /// # Safety
    /// `data` is the place of a record a waker was made of for a session of this type
    /// (`LinkReader::waker_of`), both standing for `'a`.
    unsafe fn record_of<'a>(data: *const ()) -> Option<(&'a Self, usize)> {
        // SAFETY: the caller's: a record's place, which stands while its wakers do.
        let record = unsafe { &*data.cast::<LinkReader>() };
        // SAFETY: written by the making of a waker from a session of this type that outlives the
        // holders of the record's wakers (`LinkReader::waker_of`); the making wrote it before the
        // waker existed, so it is not null here.
        let session = unsafe {
            record
                .session
                .load(Ordering::Acquire)
                .cast::<Self>()
                .as_ref()
        };
        session.map(|session| (session, record.at))
    }

    /// Wake the thread that waits on the record's link.
    ///
    /// # Safety
    /// As [`Self::record_of`].
    #[cfg(wz_owners)]
    unsafe fn reader_wake_raw(data: *const ()) {
        // SAFETY: the caller's.
        if let Some((session, at)) = unsafe { Self::record_of(data) } {
            session.wake_reader_of(at);
        }
    }

    /// Tell the record's row that its link holds input another link's read sorted for it
    /// (`SiteFacts::tell_sorted`), then wake the thread that waits on the link. With one thread
    /// the reader is in no wait, and its next one is none, the link holding input.
    ///
    /// # Safety
    /// As [`Self::record_of`].
    #[cfg(feature = "udp-listen")]
    unsafe fn input_wake_raw(data: *const ()) {
        // SAFETY: the caller's.
        let Some((session, at)) = (unsafe { Self::record_of(data) }) else {
            return;
        };
        if let Some(face) = session.direct.get(at) {
            face.site.facts().tell_sorted();
            #[cfg(feature = "threads")]
            session.tell_sorted_behind(at);
        }
        #[cfg(feature = "threads")]
        session.wake_reader_of(at);
    }

    /// Wake the thread that waits on the link of row `at`: the owner of the face where one owns
    /// it, the session's reader otherwise.
    #[cfg(feature = "threads")]
    fn wake_reader_of(&self, at: usize) {
        #[cfg(wz_owners)]
        if self.wake_owner(at) {
            return;
        }
        #[cfg(not(wz_owners))]
        let _ = at;
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
    }

    /// # Safety
    /// As [`Self::record_of`].
    unsafe fn reader_drop_raw(_data: *const ()) {}
}

/// The wake of every owner that holds a face of the session (`Session::wake_owners`), which the
/// session's ports and dialled links wake beside its seat (`PortWakers::owners`).
#[cfg(all(wz_owners, feature = "quic"))]
struct OwnersWake<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> {
    session: NonNull<Session<L, C, Abi>>,
}

// SAFETY: the session is reached by other threads already, and what a wake reads of it, the pool it
// gives its faces to and where it lies, any of them reads. It lies where it was made until its
// drop, which takes this back from the one cell that holds it before a field of the session goes
// (`PortWakeOwner::wake_owners_with`): a wake under way holds that cell's lock, so none outlives it.
#[cfg(all(wz_owners, feature = "quic"))]
unsafe impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Send
    for OwnersWake<L, C, Abi>
{
}

// SAFETY: as for `Send`.
#[cfg(all(wz_owners, feature = "quic"))]
unsafe impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Sync
    for OwnersWake<L, C, Abi>
{
}

#[cfg(all(wz_owners, feature = "quic"))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    alloc::task::Wake for OwnersWake<L, C, Abi>
{
    fn wake(self: alloc::sync::Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &alloc::sync::Arc<Self>) {
        // SAFETY: the session outlives every wake made of this (the `Send` above).
        unsafe { self.session.as_ref() }.wake_owners();
    }
}

/// Keep in the place of the face at `at` why `endpoint` came to no link, `why`: what the session
/// ends with when the face's life ends it. Out of line and cold: the refusals of a lookup and of a
/// group's join are kept here; a dial's is kept as it is answered (`LinkSupervisor::dial`), and
/// those the life's effects leave are the look's own (`SessionState::look`).
#[cfg(any(
    feature = "lookup-walk",
    all(feature = "group", feature = "app-transport")
))]
#[cold]
#[inline(never)]
fn keep_refusal<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    session: &mut EngineState<L, C, Abi>,
    at: usize,
    endpoint: EndpointAt,
    why: Refusal,
) {
    if let Some(place) = session.faces.get_mut(at) {
        place.up.keep(endpoint, why);
    }
}

/// What a face's row lets go of before its fields drop (`PeerParts::drop_row`): its read column,
/// its pump where one is written, before the row's send place and the room the link's actions lie
/// in, as the read lets go of a link; and a hold of the send place the program kept, before the
/// place.
pub(super) fn drop_row<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    row: &mut DirectFace<L, C, Abi>,
) {
    drop_receive(&mut <CoopForm as LockForm>::get_mut(&mut row.slot).0);
    #[cfg(wz_transmit_hold)]
    row.words.transmit.release();
}

/// What the engine's other parts ask of a face's row where the row's acts reach the session itself
/// (`Session`), its clock among it.
#[cfg(all(wz_fans_out, any(wz_face_places, wz_send_lock)))]
pub(super) trait SessionRow<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>
{
    // Read where a walk finds a face by its place and not off the set it walks: a send under the
    // send lock, a get's legs, a whole put's judgement, a promise's recheck and an offer again.
    #[cfg(any(
        all(wz_send_legs, wz_send_lock),
        all(wz_request_after_take, not(wz_send_lock)),
        all(wz_face_places, wz_drops_whole),
        all(feature = "publish-targets", wz_promises, wz_face_places),
        all(
            feature = "push",
            feature = "admission-retry",
            feature = "listen",
            wz_face_places
        )
    ))]
    fn reached_by(&self, reached: &DroppedOn, at: usize) -> bool;

    #[cfg(wz_face_writes)]
    fn up_when_read(&self, reached: &DroppedOn) -> bool;
}

#[cfg(all(wz_fans_out, any(wz_face_places, wz_send_lock)))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    SessionRow<L, C, Abi> for DirectFace<L, C, Abi>
{
    /// Whether the take of a publish that read `reached`, the face at place `at` among them,
    /// found the link the face's place holds now (`Self::up_from_take`): whether the publish
    /// sends the face its leg.
    #[cfg(any(
        all(wz_send_legs, wz_send_lock),
        all(wz_request_after_take, not(wz_send_lock)),
        all(wz_face_places, wz_drops_whole),
        all(feature = "publish-targets", wz_promises, wz_face_places),
        all(
            feature = "push",
            feature = "admission-retry",
            feature = "listen",
            wz_face_places
        )
    ))]
    #[inline(always)]
    fn reached_by(&self, reached: &DroppedOn, at: usize) -> bool {
        reached.names(at, self.words.up_from_take.load(Ordering::Relaxed))
    }

    /// [`Self::reached_by`] of a place a walk read off the set itself, or found the set names:
    /// whether the face took the link its place holds now before the set was read.
    #[cfg(wz_face_writes)]
    #[inline(always)]
    fn up_when_read(&self, reached: &DroppedOn) -> bool {
        self.words.up_from_take.load(Ordering::Relaxed) <= reached.as_of()
    }
}

/// The acts of a face's row that reach the session itself, which only this module's reads take.
trait SessionRowOwn<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
{
    fn room_hold(&self) -> InPlace<L::Body>;

    #[cfg(wz_place_waits)]
    fn room_free(&self) -> bool;

    #[cfg(wz_place_waits)]
    fn leave_to_place(&self);

    fn next_input(&self, core: &mut EngineState<L, C, Abi>, now_us: u64) -> LinkInput;

    fn dial_row(&self, state: &mut EngineState<L, C, Abi>, row: usize) -> LinkInput;

    fn dial_endpoint(&self, state: &mut EngineState<L, C, Abi>, row: usize) -> LinkInput;

    #[cfg(feature = "lookup-walk")]
    fn lookup_turn(
        &self,
        state: &mut EngineState<L, C, Abi>,
        turn: LookupTurn,
    ) -> Option<LinkInput>;

    fn face_id(&self, session: &EngineState<L, C, Abi>) -> Option<FaceId>;

    unsafe fn init_at(
        at: NonNull<Self>,
        row: usize,
        #[cfg(any(feature = "listen", feature = "group"))] dials: bool,
        #[cfg(feature = "reassembly-router")] router: Option<SessionReassembly>,
    );

    #[cfg(wz_owes_answers)]
    fn end_owed_wait(&self);

    #[cfg(wz_owes_answers)]
    fn mark_owed(&self, now_us: u64, wait_us: u64) -> u64;

    #[cfg(wz_owes_answers)]
    fn owed_spent(&self) -> bool;

    #[cfg(feature = "queryable")]
    fn generation(&self) -> u64;

    #[cfg(wz_owes_answers)]
    fn answers_unsent(&self, unsent: &wz_session_core::query_plane::UnsentFinal) -> bool;

    #[cfg(any(feature = "listen", feature = "group"))]
    fn word_due_us(&self, epoch_us: u64) -> u64;

    #[cfg(any(feature = "listen", feature = "group"))]
    fn word_is_stale(&self) -> bool;

    #[cfg(any(feature = "listen", feature = "group"))]
    fn held_word_due_us(&self, epoch_us: u64, established: bool) -> u64;

    #[cfg(any(feature = "listen", feature = "group"))]
    fn read_word(&self);
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    SessionRowOwn<L, C, Abi> for DirectFace<L, C, Abi>
{
    // What a look at a face's life reads of its link and its dial, under the session's lock: the life's
    // reads of the face's record, which reach nothing of the face's read slot.

    /// The row's place for its link as the holder a dial writes its link in (`MadeHold`), the
    /// link it makes owned by the face's link until it is placed (`Link::Made`). Asked only
    /// while the row holds no link: the read let go of the last one, and where a send on another
    /// thread may still hold its parts, a dial is begun only once they went (`Self::room_free`),
    /// so one under way answers into a free place.
    fn room_hold(&self) -> InPlace<L::Body> {
        // SAFETY: the place lies in the row, which is kept while the session is, and holds no link
        // while a dial is begun or answered (above); the session's lock, which a dial is asked
        // under, lets nothing else write it.
        unsafe { InPlace::new(self.body.link.room()) }
    }

    /// Whether the row's place for a link holds none of its last link: the row's state says the
    /// parts of its last link went (`Self::actions_placed`), or a try of the face's send place
    /// takes it, which lets those parts go as it is taken. A try that finds the place held by a
    /// send leaves it as it is.
    #[cfg(wz_place_waits)]
    fn room_free(&self) -> bool {
        if !self.words.actions_placed.load(Ordering::Acquire) {
            return true;
        }
        drop(self.site.try_hold_for_placing());
        !self.words.actions_placed.load(Ordering::Acquire)
    }

    /// Leave the face's send place, whose holder keeps the parts of the row's last link, a tell:
    /// the holder wakes the row's reader as it lets go, and the look that brings is owed whatever
    /// the life's time (`Left::Placing`), where the work left is made again
    /// (`Session::look_input`). Marked before the tell is left: the tell may be made at once, on
    /// this thread, and the look it brings reads the mark.
    #[cfg(wz_place_waits)]
    #[cold]
    #[inline(never)]
    fn leave_to_place(&self) {
        self.words.left.set(Left::Placing);
        self.site.tell_reader_or_next();
    }

    /// What the link brings to its life at this look, at `now_us`: a handshake completed, a pump
    /// that ended or was asked to, a dial the network answered, the node its link reached, the
    /// departure of the link it lost, or only the time, as the supervisor reads every face's link
    /// (`LinkSupervisor::read_face`). A dial that answered hands its link to the face's record, or
    /// why it was refused to the face's place (`LinkSupervisor::answer_dial`).
    fn next_input(&self, core: &mut EngineState<L, C, Abi>, now_us: u64) -> LinkInput {
        // A lookup under way is the dial of the walk's first row, and holds no link yet.
        #[cfg(feature = "lookup-walk")]
        if let Some(input) = self.lookup_turn(core, LookupTurn::Step(now_us)) {
            return input;
        }
        let at = self.at();
        let transport = &mut core.engine.transport;
        let read = transport.links.read_face(
            &mut core.faces,
            at,
            now_us,
            &transport.endpoints,
            &mut self.room_hold(),
        );
        if wz_session_core::link_life::PEER_CLOSE_MAY_BE_FINAL && read.closed_by_peer {
            if let Some(place) = core.faces.get_mut(at) {
                place.life.closed_by_peer();
            }
        }
        read.input
    }

    /// Dial the session's endpoint at `row` for the face, as the life asked: what the dial came to
    /// at once. The dial lies in the face's row of the dials, as every dial under way does, and is
    /// asked there.
    fn dial_row(&self, state: &mut EngineState<L, C, Abi>, row: usize) -> LinkInput {
        // The first row of a walk that looks its node up is the lookup's: it writes the rows.
        #[cfg(feature = "lookup-walk")]
        if row == 0 {
            if let Some(input) = self.lookup_turn(state, LookupTurn::Begin) {
                return input;
            }
        }
        self.dial_endpoint(state, row)
    }

    /// Dial the endpoint the session writes at `row`, the row the face's life dials, as
    /// [`Self::dial_row`] does where no lookup is the row's dial: begun in the face and asked there
    /// once (`LinkSupervisor::dial`).
    fn dial_endpoint(&self, state: &mut EngineState<L, C, Abi>, row: usize) -> LinkInput {
        let transport = &mut state.engine.transport;
        transport.dial_endpoint(&mut state.faces, self.at(), row, &mut self.room_hold())
    }

    /// The lookup of the node of the dial role's walk, where the session looks it up
    /// (`DialFrom::LookedUp`): begun where the life asks the walk's first row dialled (`Begin`),
    /// the rows the last one wrote let go of, the walk told it goes over the lookup's row alone and
    /// the Scout sent; stepped at a look's `now_us` while one is under way (`Step`). A node found
    /// has its locators written as the walk's rows, the walk told it goes over them, and the first
    /// dialled at once in the lookup's place; none found, or no socket that opens, is the lookup's
    /// row refused. A lookup still waiting holds the dial under way to the lookup's budget
    /// (`LinkLife::hold_dial_until`). What it came to for the face's life; `None` for a face that
    /// dials what its config lists, or no lookup under way to step.
    // Out of line: the open's look and the read's look each reach it, by the dial and by the input.
    #[cfg(feature = "lookup-walk")]
    #[inline(never)]
    fn lookup_turn(
        &self,
        state: &mut EngineState<L, C, Abi>,
        turn: LookupTurn,
    ) -> Option<LinkInput> {
        use crate::look_up::LookStep;
        // Only the dial role's face, at the table's first row, walks over the session's own
        // endpoints.
        let at = self.at();
        if at != 0 {
            return None;
        }
        // The rows the node a look found is written as; a look that found none writes none.
        let rows = match turn {
            LookupTurn::Begin => {
                let now_us = state.engine.now_us();
                let ask = state.engine.config.look_ask()?;
                let lookup = state.engine.lookup.as_mut()?;
                state.engine.transport.endpoints.clear_dials();
                if let Some(place) = state.faces.get_mut(at) {
                    place.life.walk_over(1);
                }
                // The session's own zid where the look names it, as zenoh-pico's does, or the
                // ask's.
                let asker = if ask.names_session {
                    Some(state.engine.transport.wire_zid)
                } else {
                    ask.scout.zid
                };
                if lookup.begin(ask, asker, now_us) {
                    return Some(LinkInput::DialPending);
                }
                0
            }
            LookupTurn::Step(now_us) => {
                let lookup = state.engine.lookup.as_mut()?;
                match lookup.step(now_us) {
                    LookStep::Idle => return None,
                    LookStep::Waiting => {
                        if let (Some(place), Some(until_us)) =
                            (state.faces.get_mut(at), lookup.until_us())
                        {
                            place.life.hold_dial_until(until_us);
                        }
                        return Some(LinkInput::Tick);
                    }
                    LookStep::NoneFound => 0,
                    LookStep::Found => {
                        let endpoints = &mut state.engine.transport.endpoints;
                        endpoints.clear_dials();
                        lookup.write_rows(|text| endpoints.write_dial(text).is_ok())
                    }
                }
            }
        };
        if rows == 0 {
            keep_refusal(state, at, EndpointAt::Dial(0), Refusal::NoNodeFound);
            return Some(LinkInput::DialRefused);
        }
        if let Some(place) = state.faces.get_mut(at) {
            place.life.walk_over(rows);
        }
        Some(self.dial_endpoint(state, 0))
    }

    /// The id of the face whose row this is: read off the face's record, or, where the dial
    /// role's face is the only face, that face's own, which the build knows.
    fn face_id(&self, session: &EngineState<L, C, Abi>) -> Option<FaceId> {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            session.faces.get(self.at()).map(|place| place.id)
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            debug_assert!(
                session
                    .faces
                    .get(0)
                    .is_some_and(|place| place.id == DIAL_FACE),
                "the dial role's face keeps its row and its id"
            );
            Some(DIAL_FACE)
        }
    }

    /// The face of the face table's row `row` of a session, whose Router is `router` where its
    /// faces hold one (`reassembly-router`), lent through the face's own cell, with no link yet,
    /// made in `at` with its lock: the dial role's, whose life dials, where `dials`, and held by no
    /// face elsewhere.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The face is not moved from `at` until it is dropped there.
    // Out of line where the rows are made by two callers, the open's and a row made again later
    // (`make_face_row`): one body rather than a copy of the row's fields in each, measured 532 B
    // less in the peer image. A build with neither listen nor group makes the dial role's row
    // alone (`init_face_rows`), where the call alone was measured 137 B more in the client image.
    #[cfg_attr(any(feature = "listen", feature = "group"), inline(never))]
    unsafe fn init_at(
        at: NonNull<Self>,
        row: usize,
        #[cfg(any(feature = "listen", feature = "group"))] dials: bool,
        #[cfg(feature = "reassembly-router")] router: Option<SessionReassembly>,
    ) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` that stays there (the caller's contract),
        // so each field is too, and each is written once.
        unsafe {
            // The read half is written part by part where it lies: the rooms of the link's records
            // and of its pump, which no making writes, are most of it.
            let read = <CoopForm as LockForm>::init_lock_at(NonNull::new_unchecked(
                addr_of_mut!((*at).slot).cast::<RowSlot<L, C, Abi>>(),
            ));
            FaceRead::write_at(
                addr_of_mut!((*read.as_ptr()).0),
                |rx| {
                    LinkRx::write_at(
                        rx,
                        #[cfg(feature = "reassembly-router")]
                        router,
                    );
                },
                |beside| RowRecords::write_empty(beside),
            );
            addr_of_mut!((*at).words.gate).write(FaceGate(RowGate::empty()));
            addr_of_mut!((*at).words._of).write(PhantomData);
            addr_of_mut!((*at).words.row).write(row);
            addr_of_mut!((*at).site).write(core::mem::ManuallyDrop::new(RowSite::empty()));
            #[cfg(wz_transmit_hold)]
            addr_of_mut!((*at).words.transmit).write(TransmitKept::new());
            addr_of_mut!((*at).words.owes).write(owed::OwesMark::new());
            #[cfg(feature = "threads")]
            addr_of_mut!((*at).words.actions_placed).write(AtomicBool::new(false));
            #[cfg(wz_place_waits)]
            addr_of_mut!((*at).words.left).write(LeftWord::new());
            #[cfg(wz_put_marks)]
            addr_of_mut!((*at).words.put_holds).write(AtomicBool::new(false));
            #[cfg(feature = "router")]
            addr_of_mut!((*at).words.routed).write(AtomicBool::new(false));
            #[cfg(feature = "router")]
            addr_of_mut!((*at).words.gated).write(AtomicBool::new(false));
            #[cfg(wz_owners)]
            addr_of_mut!((*at).words.shares_port).write(AtomicBool::new(false));
            #[cfg(all(feature = "router", wz_face_joins))]
            addr_of_mut!((*at).words.routed_joined).write(AtomicBool::new(false));
            #[cfg(all(feature = "router", wz_router_resource_snapshot))]
            addr_of_mut!((*at).words.last_reading).write(wz_host_sync::Mutex::new(None));
            // The rooms of the row's link (`session`, `body`) are left as they lie, which their type
            // allows: no link is placed yet, and what a placing writes there is written then.
            addr_of_mut!((*at).group).write(());
            // Each placing readies the gates for its own link. Written once here, for the row's
            // life, and never dropped: the gates hold words and nothing else.
            PeerCommon::write_at((*at).common.place().as_ptr(), 0);
            #[cfg(wz_face_joins)]
            {
                addr_of_mut!((*at).words.kernel_holds).write(AtomicUsize::new(0));
                addr_of_mut!((*at).words.joined_links).write(AtomicUsize::new(0));
                #[cfg(wz_push_runs)]
                addr_of_mut!((*at).words.joins).write(AtomicUsize::new(0));
                addr_of_mut!((*at).words.kernel_of).write(AtomicPtr::new(core::ptr::null_mut()));
                addr_of_mut!((*at).words.joined_taken).write(AtomicBool::new(false));
                addr_of_mut!((*at).words.carried).write(AtomicBool::new(false));
                #[cfg(wz_joins_apart)]
                addr_of_mut!((*at).words.close_left).write(AtomicBool::new(false));
            }
            #[cfg(any(wz_owners, feature = "udp-listen"))]
            addr_of_mut!((*at).words.reader).write(LinkReader::new(row));
            addr_of_mut!((*at).words.read.due).write(RowTimers::never());
            // The dial role's row holds its face for the table's life; any other holds none and
            // rests from its making.
            #[cfg(all(any(feature = "listen", feature = "group"), not(wz_face_spans)))]
            addr_of_mut!((*at).words.read.marks).write(FaceMarks::new(
                if dials { RowKind::Face } else { RowKind::Free },
                !dials,
            ));
            // In the blocks of the face table's span the marks word lies zero, holding nothing,
            // and a walk reads it with no lock while the row is made: its bits are set by
            // read-modify-write, and its made mark last, by the rows' table (`MarkedRow`).
            #[cfg(wz_face_spans)]
            {
                let marks = &*core::ptr::addr_of!((*at).words.read.marks);
                if dials {
                    marks.set_kind(RowKind::Face);
                } else {
                    marks.set_rests(true);
                }
            }
            #[cfg(any(wz_face_places, wz_send_lock))]
            addr_of_mut!((*at).words.up_from_take).write(AtomicU64::new(0));
            #[cfg(wz_kept_reports)]
            addr_of_mut!((*at).words.link_slot).write(super::link_sets::SlotWord::new());
            #[cfg(feature = "queryable")]
            addr_of_mut!((*at).words.generation).write(AtomicU64::new(0));
            #[cfg(wz_owes_answers)]
            addr_of_mut!((*at).words.owed_since_us).write(AtomicU64::new(0));
            #[cfg(wz_owes_answers)]
            addr_of_mut!((*at).words.owed_spent).write(AtomicBool::new(false));
            #[cfg(wz_plans)]
            super::plan::FaceLegs::init_at(addr_of_mut!((*at).words.legs));
            #[cfg(wz_runtime_room_promises)]
            addr_of_mut!((*at).words.promises)
                .write(wz_session_core::promise_word::PromiseWord::new());
            #[cfg(any(feature = "listen", feature = "group"))]
            {
                addr_of_mut!((*at).words.due_word).write(RowWord(
                    <LinkWord as wz_session_core::runtime_cell::WordCell>::new(
                        wz_session_core::due_word::NO_DUE,
                    ),
                ));
            }
        }
    }

    /// The face's link owes nothing: its wait for room (`Self::mark_owed`) ends, one under way or
    /// spent alike, so what it owes next waits its own. One load where none was under way.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    fn end_owed_wait(&self) {
        if self.words.owed_since_us.load(Ordering::Relaxed) != 0 {
            self.words.owed_since_us.store(0, Ordering::Relaxed);
            self.words.owed_spent.store(false, Ordering::Relaxed);
            self.words.owes.end_wait();
        }
    }

    /// The face's link owes answers at `now_us`: its wait for room begins now where none had
    /// begun, and is spent once `wait_us` passed since it began (`Self::owed_spent`). When the
    /// wait ends.
    #[cfg(wz_owes_answers)]
    fn mark_owed(&self, now_us: u64, wait_us: u64) -> u64 {
        let since = match self.words.owed_since_us.load(Ordering::Relaxed) {
            0 => {
                let since = now_us.max(1);
                self.words.owed_since_us.store(since, Ordering::Relaxed);
                self.words.owes.begin_wait();
                since
            }
            since => since,
        };
        let ends_us = since.saturating_add(wait_us);
        self.words
            .owed_spent
            .store(now_us >= ends_us, Ordering::Relaxed);
        ends_us
    }

    /// Whether the face's wait for room for what its link owes is spent (`Self::mark_owed`): what
    /// it owes is then sent past its wait.
    #[cfg(wz_owes_answers)]
    fn owed_spent(&self) -> bool {
        self.words.owed_spent.load(Ordering::Relaxed)
    }

    /// The generation of the link the row holds (`DirectWords::generation`), zero for none.
    #[cfg(feature = "queryable")]
    #[inline(always)]
    fn generation(&self) -> u64 {
        self.words.generation.load(Ordering::Relaxed)
    }

    /// Whether a Final left in its query's row goes on the link the row holds: its query came on
    /// that link, which the face still holds (`Self::generation`). Zero is no link's generation,
    /// and the key of no Final a link's query left.
    #[cfg(wz_owes_answers)]
    fn answers_unsent(&self, unsent: &wz_session_core::query_plane::UnsentFinal) -> bool {
        let generation = self.generation();
        generation != 0 && unsent.is_of(generation)
    }

    /// When the row's link's due word says the link is next due, in microseconds from
    /// `epoch_us`, `u64::MAX` while the link is not established: what a link let go of left in
    /// the word ends no wait. Read by the walk of the rows' dues (`Session::rows_due_us`)
    /// and by the face's own turn (`Session::step_owed`).
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn word_due_us(&self, epoch_us: u64) -> u64 {
        if !self.site.facts().read().established {
            return u64::MAX;
        }
        let due_ms = wz_session_core::due_word::wait_due_ms(&self.words.due_word.0);
        epoch_us.saturating_add(due_ms.saturating_mul(1000))
    }

    /// Whether the row's link's word is to be read anew off the link (`Self::read_word`).
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn word_is_stale(&self) -> bool {
        wz_session_core::due_word::wait_due_ms(&self.words.due_word.0)
            == wz_session_core::due_word::DUE_READ_ANEW
    }

    /// `Self::word_due_us` for a wait, the row's link `established` or not: the word is read anew
    /// first where the link left it so, so the wait is for what the link's timers hold and no pass
    /// is spent only reading them. Its caller sits in the reader's seat.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn held_word_due_us(&self, epoch_us: u64, established: bool) -> u64 {
        use wz_session_core::due_word::{wait_due_ms, DUE_READ_ANEW};
        let mut due_ms = wait_due_ms(&self.words.due_word.0);
        if due_ms == DUE_READ_ANEW {
            cold_path();
            self.read_word();
            due_ms = wait_due_ms(&self.words.due_word.0);
        }
        if established {
            epoch_us.saturating_add(due_ms.saturating_mul(1000))
        } else {
            u64::MAX
        }
    }

    /// The link's due read through the face's pump and held in its word (`LinkRecord::due_ms`, the
    /// one read every wait of a link makes). Where reads lead and follow each other, a slot another
    /// read holds is left to it: its step holds the due as it ends. A group's row holds its group's
    /// due, which its step reads. Its caller sits in the reader's seat.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(never)]
    fn read_word(&self) {
        #[cfg(feature = "group")]
        if self.words.read.marks.kind() == RowKind::Group {
            return;
        }
        #[cfg(wz_leaders)]
        let Some(mut held) = self.try_slot() else {
            return;
        };
        #[cfg(not(wz_leaders))]
        let mut held = self.hold_slot();
        let read = &mut held.0;
        if records_of(read).is_none() {
            return;
        }
        // SAFETY: as `pump_of`'s: the records are held exactly while the pump is written in its
        // place, and the slot, held until this call ends, lends it to this read alone.
        let pump = unsafe { LinkRx::link_mut(&mut read.rx_mut().held) };
        let _ = pump.due_ms(pump.now_ms());
    }
}

/// Which turn of the dial role's lookup a face makes (`DirectFace::lookup_turn`).
#[cfg(feature = "lookup-walk")]
#[derive(Clone, Copy)]
enum LookupTurn {
    /// The life asked the walk's first row dialled: the lookup begins.
    Begin,
    /// A look at the session's clock reading, in microseconds: the lookup under way is stepped.
    Step(u64),
}

/// What the service of a face's debts before its input (`Session::serve_debts`) leaves the step
/// that reads it.
struct DebtsServed {
    /// The step takes none of the link's input: its time is served alone.
    stopped: bool,
    /// Something was asked of the link's session from outside its loop, which its service raises.
    asked: bool,
    /// The Requests kept while the link owed are handed first: it owes none now.
    #[cfg(wz_owes_answers)]
    hands_kept: bool,
}

impl DebtsServed {
    /// What a face that owes nothing is served.
    const NONE: Self = Self {
        stopped: false,
        asked: false,
        #[cfg(wz_owes_answers)]
        hands_kept: false,
    };
}

/// Whether a step asks a link's session itself for what was asked of it from outside its loop: in a
/// build whose rows keep no due word a step reads, and in one whose links may be several of one
/// session, each told of the transport deleted on another by the session alone. Elsewhere the
/// request has the link's due read at once (`SessionLinkActions::request_congestion_close`).
const ASKS_OUT_OF_BAND: bool = cfg!(any(
    feature = "transport-multilink",
    not(any(feature = "listen", feature = "group"))
));

/// What a face owes still after its input was read (`Session::debts_left`), as its facts are told
/// (`DirectFace::tell_facts`).
struct DebtsLeft {
    /// Its link is waited on for its room as well as its input.
    waits_room: bool,
    /// Another send holds what the debt is written under, and wakes the read as it lets go
    /// (`Session::waits_holder`): the face is stepped each pass meanwhile and its link waited on
    /// for its input alone, whatever `waits_room` says.
    #[cfg(wz_place_waits)]
    waits_holder: bool,
    /// Its read stops for that room, the input it holds left unread.
    stopped: bool,
    /// When its row is due for what it owes, `u64::MAX` where no time is.
    due_us: u64,
}

impl DebtsLeft {
    /// What a face that owes nothing leaves.
    const NONE: Self = Self {
        waits_room: false,
        #[cfg(wz_place_waits)]
        waits_holder: false,
        stopped: false,
        due_us: u64::MAX,
    };
}

/// What a row's send place, found held by a send, left the row owing (`DirectFace::left`).
#[cfg(wz_place_waits)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
enum Left {
    /// Nothing.
    None = 0,
    /// What the next look takes the place for: the placing of the link the face's record holds
    /// (`Session::leave_placing`). A group's row leaves none: its look takes the place it changes.
    Placing = 1,
    /// The parts of a link the row lost after it joined the face of another row, whose sends
    /// reach it under that face's place: they go only once that place was free after the link
    /// left the face (`Session::pay_joined`), and a placing of the row's next link waits for that
    /// (`Session::begin_handshake`).
    #[cfg(wz_joins_apart)]
    JoinedOwed = 2,
}

/// The word a row's [`Left`] lies in, in the room a flag would take.
#[cfg(wz_place_waits)]
struct LeftWord(crate::atomic::AtomicU8);

// The row's one state of what its place left it owing takes the room of a flag.
#[cfg(wz_place_waits)]
const _: () = assert!(
    core::mem::size_of::<LeftWord>() == core::mem::size_of::<AtomicBool>()
        && core::mem::align_of::<LeftWord>() == core::mem::align_of::<AtomicBool>()
);

#[cfg(wz_place_waits)]
impl LeftWord {
    const fn new() -> Self {
        Self(crate::atomic::AtomicU8::new(Left::None as u8))
    }

    /// What the row owes now. A placing is read and written by the holder of the row's read
    /// slot; joined parts under the session's lock, which every placing of a face's link is
    /// made under.
    #[inline(always)]
    fn get(&self) -> Left {
        match self.0.load(Ordering::Relaxed) {
            1 => Left::Placing,
            #[cfg(wz_joins_apart)]
            2 => Left::JoinedOwed,
            _ => Left::None,
        }
    }

    #[inline(always)]
    fn set(&self, left: Left) {
        self.0.store(left as u8, Ordering::Relaxed);
    }

    /// Take the placing the row owes, if it owes one: joined parts owed stay owed.
    #[inline(always)]
    fn take_placing(&self) -> bool {
        self.0.load(Ordering::Relaxed) == Left::Placing as u8
            && self
                .0
                .compare_exchange(
                    Left::Placing as u8,
                    Left::None as u8,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                )
                .is_ok()
    }
}

/// What a write sent as a take kept its entity's puts asks of the faces it goes to
/// (`Session::narrow_kept`), in the frame of the one call that sends it.
#[cfg(wz_kept_asks)]
pub(super) struct KeptAsks<'a> {
    #[cfg(wz_kept_lists)]
    nodes: Option<wz_session_core::peer_target::TargetNodes<'a>>,
    #[cfg(wz_kept_reports)]
    report: Option<super::link_report::ReportedLegs<'a>>,
    _lent: PhantomData<&'a ()>,
}

#[cfg(wz_kept_asks)]
impl<'a> KeptAsks<'a> {
    /// What `asks` states.
    #[inline(always)]
    pub(super) fn of(asks: &wz_session_core::publish_options::WriteAsks<'a>) -> Self {
        Self {
            #[cfg(wz_kept_lists)]
            nodes: asks.nodes(),
            #[cfg(wz_kept_reports)]
            report: asks
                .link_report()
                .map(super::link_report::ReportedLegs::new),
            _lent: PhantomData,
        }
    }

    /// The report the write's legs settle their faces in.
    #[cfg(wz_kept_reports)]
    #[inline(always)]
    pub(super) fn report(&self) -> Option<&super::link_report::ReportedLegs<'a>> {
        self.report.as_ref()
    }
}

/// The engine a face row's words are of, named by no value: what `DirectWords` owes its types to
/// in a form where none of its words names them.
type WordsOf<L, C, Abi> = fn() -> (L, C, Abi);

/// What the engine keeps of a face's row beside its parts (`PeerRow::words`): the row's place in
/// the table of faces, its marks, and the words its reads and sends share with no hold of the
/// session.
pub(super) struct DirectWords<
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
> {
    /// The engine the row is of, whose types the words of some forms name.
    _of: PhantomData<WordsOf<L, C, Abi>>,
    /// The face's row in the session's table of faces, which its life and its link lie at: fixed
    /// at the open, so it is read with no hold of the face.
    row: usize,
    /// The hold of the row's send place the program keeps across its calls
    /// (`Session::keep_transmit`): let go of as the row drops, before the place
    /// (`FaceRec::drop_row`).
    #[cfg(wz_transmit_hold)]
    transmit: TransmitKept<L, C, Abi>,
    /// Whether the actions of the last link placed in the row are still held by the parts that
    /// carry them, wherever those are (`PlacedActions`): what a placement reads to tell whether
    /// it may place the made link's now. Declared after `site`, so the row drops the parts its
    /// place holds before it.
    #[cfg(feature = "threads")]
    actions_placed: AtomicBool,
    /// What the row's send place, found held by a send, left the row owing (`Left`): its next
    /// look's placing, which the read looks at again once the place's holder wakes it
    /// (`Session::leave_placing`), or the begin of a dial whose link is written in the row's place
    /// (`DirectFace::leave_to_place`), or the parts of a joined link it lost, owed to the place of
    /// the face the link joined; beside `actions_placed`, in room the row's alignment leaves.
    #[cfg(wz_place_waits)]
    left: LeftWord,
    /// Whether a publish's send holds the row's send place now (`PutOnRow`), or the program's
    /// kept transmit hold does (`Session::keep_transmit`): set once the place is held and cleared
    /// before it is let go of, so a droppable publish that finds the place held tells such a send,
    /// which the queue profile answers, from a hold of the session's own, which it waits for
    /// (`Session::behind_held_place`).
    #[cfg(wz_put_marks)]
    put_holds: AtomicBool,
    /// Whether the engine's router holds the row's link (`Session::hold_in_router`): read and
    /// written only by the holder of the face's read slot, whose looks hand the router each link
    /// that comes up and take back each that goes, and whose walk hands the router the records of
    /// a link it holds. Beside `left`, in room the row's alignment leaves.
    #[cfg(feature = "router")]
    routed: AtomicBool,
    /// Whether the engine's router does not read the face now (`RouterInbound::read_gate`): what
    /// it fed waits for room. Its input is not taken and not waited for until the router lets it
    /// go (`Session::gate_face`), its own time served all the same.
    #[cfg(feature = "router")]
    gated: AtomicBool,
    /// Whether the row's link reads its port's socket beside the port and the links of its other
    /// peers (`FacePlaces::port_waits_on`), written as the link is placed by the holder of the
    /// row's read slot, who reads it too (`Session::ownable`).
    #[cfg(wz_owners)]
    shares_port: AtomicBool,
    /// Whether the router holds the row's link beside the face it joined, as that face's
    /// (`Session::hold_in_router`), and not as a face of its own: written by the holder of the
    /// row's read slot alone, as `routed` is, which it is set beside.
    #[cfg(all(feature = "router", wz_face_joins))]
    routed_joined: AtomicBool,
    /// What the link of a face the router holds counted, kept as the look that lost the link let
    /// go of it, for the router's retiring of the face after the look (`CoopFace::message_reading`):
    /// the row holds no link by then. Cleared when the router is handed the row's next link.
    #[cfg(all(feature = "router", wz_router_resource_snapshot))]
    last_reading:
        wz_host_sync::Mutex<Option<wz_session_core::resource_snapshot::BuildMessageReading>>,
    /// How many links' actions hold the kernel in `session`: the row's own, from its placing, and
    /// each link of another row that joined this face. The last to let go of it drops it.
    #[cfg(wz_face_joins)]
    kernel_holds: AtomicUsize,
    /// How many links of other rows stand joined to this face: counted up at a join and down at
    /// the joined link's loss, both under the session's lock, while the kernel's holds go only
    /// as each link's parts go, which may be after its loss (`DirectIo::behind`).
    #[cfg(wz_face_joins)]
    joined_links: AtomicUsize,
    /// How many links of other rows ever joined this row's face, counted up before
    /// `joined_links` is: a link's read forgets what it kept of the peer's naming once it finds
    /// the count moved, though the link that moved it went again (`DirectSink::one_link`).
    #[cfg(all(wz_face_joins, wz_push_runs))]
    joins: AtomicUsize,
    /// The row of the face whose kernel this row's link's actions hold once the link joined that
    /// face, null while they hold the row's own.
    #[cfg(wz_face_joins)]
    kernel_of: AtomicPtr<DirectFace<L, C, Abi>>,
    /// Whether this row's link, joined to another row's face, was taken off a port: what counts
    /// it against the session's `max_links`.
    #[cfg(wz_face_joins)]
    joined_taken: AtomicBool,
    /// Whether the face this row holds lost its own link and goes on over the links of the rows
    /// that joined it (`Self::carry_over`): its pump went, and its actions stay for its sends,
    /// which their kernel routes on the joined links.
    #[cfg(wz_face_joins)]
    carried: AtomicBool,
    /// Whether the close of this row's link, joined to another row's face, found that face's send
    /// place held and was left to the look that loses the link (`PeerSite::leave_close`). Written
    /// under the session's lock.
    #[cfg(wz_joins_apart)]
    close_left: AtomicBool,
    /// What wakes the reader of the row's link, which each link placed in the row is given
    /// (`Session::link_reader`): laid with the row, so no placing takes memory for it.
    #[cfg(any(wz_owners, feature = "udp-listen"))]
    reader: LinkReader,
    /// The number of the first take of a publish that can have found up the link the face's place
    /// holds now: one past the takes drawn when the place was given it (`Session::faces_reached`).
    /// A publish sends its leg to the face only where its own take reached the face and is this
    /// one or a later one, read with the face's place held, so a link the place was given after
    /// the take is sent nothing, though a later take found it up. Which faces a take reached is
    /// the publish's own set, not a word of the face: a later take that reaches the face tells
    /// nothing of an earlier one that did not. Written under the session's lock, which the takes
    /// are drawn under, before the link is placed; read with no order of its own, since the
    /// place's hold orders a link's placing, and the word written before it, ahead of the reading.
    #[cfg(any(wz_face_places, wz_send_lock))]
    up_from_take: AtomicU64,
    /// The slot of the row's link, which a put sent as a take kept it tells its report
    /// (`Session::narrow_kept`): told by the holder of the row's read slot as the link comes up,
    /// before a take can keep a put for it.
    #[cfg(wz_kept_reports)]
    link_slot: super::link_sets::SlotWord,
    /// The face's legs of the operations' plans, and the tickets that order the face's writers
    /// (`plan::FaceLegs`): a column of the face table, so a plan keeps no list of its faces.
    #[cfg(wz_plans)]
    legs: super::plan::FaceLegs,
    /// The generation of the link the row holds, which the queries it carries are answered under:
    /// written by the link's placing (`PlacedActions::of`), made zero by its loss
    /// (`DirectIo::lose`), as the face's facts go, and zero while the row holds none. Read with no
    /// lock by the read of the link's records (`DirectSink::link`), which holds the row's read slot,
    /// and by the send of what the face owes, which holds its send place (`Session::send_owed_at`),
    /// as the place's hold orders the placing ahead of it. The engine's record of the face keeps
    /// the generation in its facts as well: the session's state, which reads them, reaches no row.
    #[cfg(feature = "queryable")]
    generation: AtomicU64,
    /// When the read of the face's link last found it owing answers it had no room for, in the
    /// engine's microseconds, and zero while it owes none (`Session::face_owes`): written by the
    /// holder of its read slot at each walk's end, and read by each send of what is owed, which past
    /// the link's wait from it (`Session::owed_wait_on`) is settled by the session's expiry policy.
    #[cfg(wz_owes_answers)]
    owed_since_us: AtomicU64,
    /// Whether the read found the wait for room of what the face's link owes spent
    /// (`Self::owed_since_us`): each send of what it owes is then made past its wait.
    #[cfg(wz_owes_answers)]
    owed_spent: AtomicBool,
    /// What the face owes, one word (`owed::OwesMark`): answers its link had no room for, the
    /// Final of a Request its read refused for want of a row, which the mark keeps beside its word
    /// (`owed::OwesMark::first_refused`), or replies the store holds for it (`owed::OwedAnswers`); and changes
    /// of the declarations its link had no room for, where the tables keep what each face was
    /// told, written by the take that leaves it so (`Session::note_owing`). Read with no lock by
    /// the looks that find the faces owing, by the read of the face, which writes what it owes
    /// once its link has room, and by a send made after a take, which writes it first. How the
    /// session of its link ends is told in it too (`DirectEnd`).
    owes: owed::OwesMark,
    /// The read half of the face's row: when the face is next due, written by the holder of its
    /// read slot, and where the table holds rows past the dial role's the marks a walk of the
    /// rows reads, each read with no lock: a read of several faces waits for the earliest of them
    /// and passes over a row that holds no face or rests, without holding the faces' slots.
    read: ReadHalf,
    /// The word the row's link keeps its lease and keep-alive due in, lent to the link as it is
    /// placed (`Session::place_link_session`, `wz_session_core::due_word`): the row owns it, as
    /// the table outlives each link it holds, so a read's wait reads it with nothing of the link
    /// held. Read only while the row's link is established, so what a link let go of left in it
    /// ends no wait.
    #[cfg(any(feature = "listen", feature = "group"))]
    due_word: RowWord,
    /// The word the room the row's links promise is counted in, lent to each link as it is placed
    /// (`Session::place_link_session`, `wz_session_core::promise_word`): the row owns it, as the
    /// table outlives each link it holds, so a permit a publish holds across the faces it asks,
    /// with no face's place held, gives its room back here after the link it was promised on went.
    #[cfg(wz_runtime_room_promises)]
    promises: wz_session_core::promise_word::PromiseWord,
    /// The gate every send of the face's link resolves the link through (`FaceGate`): in the face,
    /// which stays where it lies for the engine's life. Declared last, so it is dropped after
    /// every part of the face whose drop may resolve a handle on it (the slot's, the send
    /// place's).
    gate: FaceGate,
}

/// The face of a session whose read steps the one link itself: the link's session and what its
/// life is carried out with (`RowRead`), behind the form's lock, which a read holds while it
/// steps the pump; and what the link's end shares with the read.
/// One row lays it out (`PeerRow`): the parts the session's lock guards, the read slot, the send
/// place, the rooms of the link's session and body, and the engine's words.
pub(super) type DirectFace<L, C, Abi> = PeerRow<super::FaceRec<C, L, Abi>>;

/// Lend `f` the send part of the group whose row is `row`, the one its send place holds
/// (`RowTx::Group`), the place taken under `key` as `take` says: whether it was lent.
#[cfg(feature = "group")]
fn lend_group<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    row: &DirectFace<L, C, Abi>,
    take: super::group::PlaceTake,
    key: PlaceKey<'_>,
    mut f: super::group::LendTx<'_, SinkOf<L>, C>,
) -> bool {
    match take {
        super::group::PlaceTake::Try => {
            let lent = row.site.try_lend_under(key, |parts| {
                let Some(group) = parts.tx().group() else {
                    return false;
                };
                f.call(group);
                true
            });
            matches!(lent, Lend::Lent(true))
        }
        super::group::PlaceTake::Hold => {
            let Some(mut send) = row.site.hold_send_under(key) else {
                return false;
            };
            let Some(group) = send.tx().and_then(|tx| tx.group()) else {
                return false;
            };
            f.call(group);
            true
        }
    }
}

/// The send place of the group's row `row` as the group reaches it with the row's type let go of.
#[cfg(feature = "group")]
fn group_send_place<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    row: &DirectFace<L, C, Abi>,
) -> super::group::GroupRowPlace<'_, SinkOf<L>, C> {
    super::group::GroupRowPlace::over(row, lend_group::<L, C, Abi>)
}

/// Place `sender`, the half of a join that sends, in the row `face` of its group as the link of a
/// face is placed (`Session::place_link_session`): the stack's datagram link over it written in the
/// row's room, the link's actions over `params` written beside it, and the two put in the row's send
/// place with the send part `part` makes of those actions, which are answered. The session of the
/// group receives on the join's other half, so the link is given no pump. The row holds no link:
/// the join before let go of its own (`DirectRowOwn::drop_join`).
#[cfg(feature = "group")]
// Out of line, for the stack: what is built here lies in this frame alone.
#[inline(never)]
fn place_group_link<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi>(
    face: &DirectFace<L, C, Abi>,
    #[cfg(wz_place_waits)] placing: &mut Option<DirectPlacing<'_, L, C, Abi>>,
    state: &mut EngineState<L, C, Abi>,
    sender: GroupOf<L>,
    params: super::group::JoinParams,
    part: impl FnOnce(LinkHandle<C, SinkOf<L>>) -> GroupTxOf<L, C>,
) -> Result<LinkHandle<C, SinkOf<L>>, LinkOpenError>
where
    Abi: EngineCallbacks,
{
    #[cfg(feature = "threads")]
    debug_assert!(
        !face.words.actions_placed.load(Ordering::Acquire),
        "a group's link is placed only once the last join's went"
    );
    // A join is made by a look, which holds the place (`Session::look`).
    #[cfg(wz_place_waits)]
    let Some(placing) = placing
    else {
        return Err(LinkOpenError::Exhausted);
    };
    let transport = &state.engine.transport;
    let links = transport.links.links();
    // Read of the session, as its links' policies are: what the socket refuses is the link's to keep.
    let holds = state.engine.policy.multicast_send_hold();
    let (opened, ()) = face.room_hold().open(&links.link_cells(), |place| {
        links
            .group_link_in(sender, holds, place)
            .map(|()| (true, ()))
    })?;
    let opened = opened.ok_or(LinkOpenError::Exhausted)?;
    let made_in = wz_session_core::session_actions::MadeIn::default();
    // As a link's (`Session::place_link_session`): a session that keeps no registry makes no
    // partition of it.
    #[cfg(feature = "transport-stats")]
    let made_in = if state.engine.keeps_registry() {
        made_in
    } else {
        made_in.unregistered()
    };
    // The join's parameters, written in the kernel's place of the row, which the last join's
    // session left holding nothing.
    // SAFETY: the row's place holds no session (above), and is this join's alone while the look
    // that makes it holds the place.
    let params = params.write(&state.engine, unsafe {
        kernel_params::<FaceRec<C, L, Abi>>(face.session.place())
    });
    let (held, actions) = transport.place_actions(
        opened,
        (params, made_in),
        state.engine.session_time.clone(),
        (SessionRole::Initiator, false),
        wz_runtime_coop::transport::RowLend {
            // The row's word is the due of the group's session, which steps the link.
            due: None,
            // SAFETY: as `Session::place_link_session`'s: the word is the row's, which outlives
            // every link it holds and every permit of their promises.
            #[cfg(wz_runtime_room_promises)]
            promises: Some(unsafe {
                wz_session_core::promise_word::PromiseLend::new(&face.words.promises)
            }),
            session: face.session.place(),
            gate: &face.words.gate.0,
        },
    );
    // SAFETY: the row's gates are written as the row is (`DirectFace::init_at`).
    actions.reopen_peer(unsafe { face.common.place().as_ref() });
    let tx = part(actions.clone());
    // A group's queries are answered under the generation of its join, which the group's row
    // keeps: the row's link answers none of its own.
    let placed = PlacedActions::of(
        face,
        held,
        #[cfg(feature = "queryable")]
        wz_session_core::query_plane::LOCAL_QUERY,
    );
    let make = move || DirectParts {
        tx: RowSend::of(RowTx::Group(tx)),
        link: Some(LinkCells {
            placed,
            // Nothing is left to the place of a group's row for its reader (`FaceSite`'s tells).
            #[cfg(feature = "threads")]
            reader: None,
        }),
        of: PhantomData,
    };
    #[cfg(wz_place_waits)]
    placing.fill(make);
    #[cfg(not(wz_place_waits))]
    face.site.fill_under(PlaceKey::under(state), make);
    Ok(actions)
}

/// Let go of the join the group's row `face` holds, `slot` its read slot, in the row and in the
/// group's face, under `placing` as `DirectFace::drop_join` lets go of its link.
#[cfg(feature = "group")]
fn let_go_join<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    state: &EngineState<L, C, Abi>,
    face: &DirectFace<L, C, Abi>,
    slot: &mut RowRead<L, C, Abi>,
    #[cfg(wz_place_waits)] placing: Option<&mut DirectPlacing<'_, L, C, Abi>>,
) {
    #[cfg(any(feature = "link-facts", feature = "transport-stats"))]
    if let Some(group) = super::group_at(&state.faces, face.at()) {
        group.let_go_link();
    }
    face.drop_join(
        slot,
        PlaceKey::under(state),
        #[cfg(wz_place_waits)]
        placing,
    );
}

/// What the stack's answer of the join the group's row `face` holds unopened, `slot` its read
/// slot, is to the group's life, as the answer of a dial is to a link's: the group joined, the
/// answer a program has yet to give, or the join refused, which is let go of with why kept in the
/// group's face. A stack that answers as it is asked joined every group it did not refuse. Asked
/// with the row's send place held, as a look at a group's life holds it.
#[cfg(feature = "group")]
fn join_answered<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    state: &mut EngineState<L, C, Abi>,
    face: &DirectFace<L, C, Abi>,
    slot: &mut RowRead<L, C, Abi>,
    #[cfg(wz_place_waits)] placing: Option<&mut DirectPlacing<'_, L, C, Abi>>,
) -> LinkInput {
    #[cfg(feature = "app-transport")]
    {
        use wz_runtime_coop::group_transport::GroupOpen;
        let Some(pump) = slot.rx_mut().pump_mut() else {
            return LinkInput::Tick;
        };
        match pump.waiting() {
            Some(GroupOpen::Joined) => LinkInput::DialMade,
            Some(GroupOpen::UnderWay) => LinkInput::DialPending,
            Some(GroupOpen::Refused) => {
                let at = face.at();
                let_go_join(
                    state,
                    face,
                    slot,
                    #[cfg(wz_place_waits)]
                    placing,
                );
                keep_refusal(state, at, EndpointAt::Unnamed, Refusal::GroupLinkDidNotOpen);
                end_join_retry(state, at);
                LinkInput::DialRefused
            }
            None => LinkInput::Tick,
        }
    }
    #[cfg(not(feature = "app-transport"))]
    {
        let _ = (state, face, slot);
        #[cfg(wz_place_waits)]
        let _ = placing;
        LinkInput::DialMade
    }
}

/// A join the stack took and whose link did not open, or that a program refused, is tried again
/// by the open under `group-join-retry` alone: without it the group's life, at place `at`, has no
/// try of the open left.
#[cfg(feature = "group")]
#[inline(always)]
fn end_join_retry<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    state: &mut EngineState<L, C, Abi>,
    at: usize,
) {
    #[cfg(not(feature = "group-join-retry"))]
    if let Some(place) = state.faces.get_mut(at) {
        place.life.end_retry();
    }
    #[cfg(feature = "group-join-retry")]
    let _ = (state, at);
}

/// The refusal a group's life at place `at` ends its session with, `why` what the look kept of
/// the group's one endpoint: the group named by its row of the config, as the open names it.
#[cfg(feature = "group")]
fn group_refusal(at: usize, why: TransportRefusal) -> TransportRefusal {
    match (why, super::group::group_row(at)) {
        (TransportRefusal::Unreachable(refused), Some(row)) => {
            TransportRefusal::Group(EndpointRefusal::new(EndpointAt::Group(row), refused.why))
        }
        (why, _) => why,
    }
}

/// A word of a face row's read half (`ReadHalf`): the atomic word where the read task and the
/// program's reads load it from several threads, and a cell where one thread makes every read.
#[cfg(feature = "threads")]
pub(super) type ReadWord = LinkWord;
#[cfg(not(feature = "threads"))]
pub(super) type ReadWord = core::cell::Cell<u64>;

/// What a group's send part holds of its row (`group::GroupTx::join_now`): the row's pump entry and
/// the session's reader's wake, which a send through the part that leaves the group work writes
/// and wakes, as a link's parts are lent their row's due word and the reader's waker
/// (`DirectParts::reader`). Given to the part as it is placed in the row's send
/// place (`Session::make_groups`).
#[cfg(feature = "group")]
pub(super) struct RowWake {
    /// The row's pump entry, valid where it lies for as long as the wake lives, as the reader's
    /// wake is: made only by `Session::row_wake`, of a row and a session that outlive the row's
    /// send place, and so the send part it holds.
    entry: NonNull<TimerEntry<ReadWord>>,
    /// The session's one wake, the one its reader's seat waits on (`Session::reader_wake`),
    /// borrowed where it lies as the entry is: no clone of it is kept, so a send
    /// part holds nothing to let go of. None where one thread makes every read, as the read that
    /// follows a send finds the row due.
    #[cfg(feature = "threads")]
    reader: NonNull<Option<core::task::Waker>>,
    /// How many reads of the session wait on that wake now (`Session::readers_waiting`),
    /// borrowed where it lies as the wake is.
    #[cfg(wz_tx_coalesce)]
    waiting: NonNull<crate::atomic::AtomicUsize>,
}

#[cfg(feature = "group")]
impl RowWake {
    /// Have the row due at once and wake the session's reader. It ends a send made with the row's
    /// send place held, and in the one-lock form the session's lock, so it does no more than this:
    /// it lowers the row's entry, a word a wait reads with no lock, and wakes
    /// the session's wake, the one a link's parts wake as their holder leaves a write owed; it
    /// takes none of the session's locks and calls nothing of the program's. The reader's turn of
    /// the row, which reads the clock, writes when the group is next due (`Session::group_step`).
    /// Out of line: a socket with no room leaves the group work, and so, where the build carries
    /// `group-tx-coalesce`, does a frame a message left open for the messages after it
    /// (`group::GroupTx::push`), once each time it is left; cold where only the socket does.
    #[cfg_attr(not(wz_tx_coalesce), cold)]
    #[inline(never)]
    pub(super) fn arm(&self) {
        // SAFETY: the entry stays valid while the wake lives (`Self::entry`).
        unsafe { self.entry.as_ref() }.lower(0);
        // SAFETY: as the entry's; the session lets its wake go only in its drop, which no send
        // runs beside.
        #[cfg(feature = "threads")]
        if let Some(reader) = unsafe { self.reader.as_ref() } {
            reader.wake_by_ref();
        }
    }

    /// Whether a read of the session waits on its wake now, which [`Self::arm`] rings: a frame
    /// left open for the messages after it is then sent at that read's next step. A read that
    /// waits in a group's receive, which leaves the wake out, or none at all, is not counted.
    #[cfg(wz_tx_coalesce)]
    pub(super) fn reader_waits(&self) -> bool {
        // SAFETY: as the entry's (`Self::arm`).
        unsafe { self.waiting.as_ref() }.load(Ordering::Acquire) > 0
    }
}

/// A read's wait on the session's wake, counted for as long as it lasts
/// (`Session::readers_waiting`), the count let go of however the wait ends.
#[cfg(wz_tx_coalesce)]
struct WakeWait<'s>(&'s crate::atomic::AtomicUsize);

#[cfg(wz_tx_coalesce)]
impl<'s> WakeWait<'s> {
    /// Count a wait that begins now on `waiting`.
    fn enter(waiting: &'s crate::atomic::AtomicUsize) -> Self {
        waiting.fetch_add(1, Ordering::AcqRel);
        Self(waiting)
    }
}

#[cfg(wz_tx_coalesce)]
impl Drop for WakeWait<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The read half of a face's row (`wz_session_core::face_read`), each column one owner's word that
/// every reader loads with no lock.
///
/// - `due`: when the face is next due by its life or its pump, written by the holder of the
///   face's read slot (`DirectFace::drop_pump`, `Session::walk`). The one face's read holds its slot across its wait and
///   reads it there; a read of several faces waits for the earliest of the rows' with none held.
/// - `marks`, where the table holds rows past the dial role's: whether the row holds a face, so a
///   read turns it (set as the row is given a link taken off a port or a dial attached beside the
///   dial role's, cleared as that face goes; the dial role's row holds its face for the table's
///   life), or a group's session, which a read steps where its walk reaches the row (marked at the
///   group's join for the table's life, `PumpRows::hold_group`); whether the face rests, with
///   nothing a look would move (no pump, no dial and no opened link, a life idle or closed with no
///   wake, no chain in its Router), so a read passes it over while it turns another and a
///   publish's walk tries no leg on it (a row past the dial role's rests from its making, and is
///   woken where its slot is given a link and where it is given a face). The kind and the rest are
///   written under the session's lock, outside the slot, as an attach holds that lock and not the
///   face's slot. A face that does not rest is looked at where its life's entry comes, and stepped
///   with no look otherwise (`Session::row_turn`).
pub(super) struct ReadHalf {
    due: RowTimers<ReadWord>,
    #[cfg(any(feature = "listen", feature = "group"))]
    marks: FaceMarks<ReadWord>,
}

// SAFETY: without `threads` the words are cells, and every reader and writer of them runs on the one
// thread that steps the session: no read task starts, and a program that calls one session from
// two threads orders those calls itself (the crate's `threads` feature).
#[cfg(not(feature = "threads"))]
unsafe impl Sync for ReadHalf {}

/// The rows of the read slots' table, where they lie. Where the build takes no face beside the dial
/// role's, its one row lies inline in the engine's place, so a reach of it is a constant offset of
/// that place and every bound and index of the table a constant. Where the session has a place past
/// the dial role's (`crate::arena::TAKES_FACES`), each row is a block of the face table's span, the
/// dial role's the first of them: a port's connection or an attach takes a row past it, and a
/// group's row holds the group's session (`Session::row_turn`). In every form a row's locked part
/// is its place of the session's table of faces (`registry::FacePlaceStore`).
#[cfg(not(any(feature = "listen", feature = "group")))]
pub(super) type FaceSlots<L, C, Abi> = [DirectFace<L, C, Abi>; 1];
#[cfg(wz_face_spans)]
pub(super) type FaceSlots<L, C, Abi> =
    wz_runtime_coop::once_rows::BlockRows<DirectFace<L, C, Abi>, { crate::arena::MAX_FACE_SETS }>;
// SAFETY: the made mark is a bit of the row's marks word (`FaceMarks::made`), which a word of zero
// bytes reads clear, which the row's maker writes by read-modify-write alone (`DirectFace::init_at`)
// and whose bit only `mark_made` sets, after the maker wrote the row whole; read and set
// atomically where reads run on several threads, and on one thread otherwise.
#[cfg(wz_face_spans)]
unsafe impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>
    wz_runtime_coop::once_rows::MarkedRow for DirectWords<L, C, Abi>
{
    #[inline(always)]
    unsafe fn made_at(at: NonNull<Self>) -> bool {
        // SAFETY: the caller's contract: the row's bytes are a row's or zero, a word either way.
        unsafe { (*core::ptr::addr_of!((*at.as_ptr()).read.marks)).made() }
    }

    #[inline(always)]
    unsafe fn mark_made(at: NonNull<Self>) {
        // SAFETY: as `made_at`.
        unsafe { (*core::ptr::addr_of!((*at.as_ptr()).read.marks)).set_made() }
    }
}

/// The rows of the read slots' table in the blocks of the face table's span, no table made over
/// them yet: what the open holds until it makes the table (`with_dial_row`).
#[cfg(wz_face_spans)]
pub(super) type UnmadeFaceSlots<L, C, Abi> = wz_runtime_coop::once_rows::UnmadeBlockRows<
    DirectFace<L, C, Abi>,
    { crate::arena::MAX_FACE_SETS },
>;

/// Every face the read steps itself, the pump's rows of the session's faces in the order of the
/// face table's places (`wz_runtime_coop::pump_rows`): the dial role's first, held for the
/// table's life, and, where the session has places past it, one for each of them
/// (`FaceSlots`). Each face has its own read slot, Router and send place, so a face's read and its
/// sends never wait on another face's; and none moves, so the session's record of a face reaches
/// its place by a handle.
pub(super) type DirectRows<L, C, Abi> = PumpRows<FaceSlots<L, C, Abi>>;

/// A face's block is its row and nothing else, and the row's locked part, the face's place, lies
/// inside it: one stride reaches the place and the row. Turned red by a block that lays a place
/// beside the row again (`Session::FACE_ROW_BYTES` past the row's bytes), or by a place that lies
/// outside its row (`PeerRow::locked_at`).
#[cfg(all(test, feature = "std", wz_face_spans))]
#[test]
fn a_faces_place_lies_in_its_row_and_the_block_is_the_row() {
    use core::mem::{size_of, MaybeUninit};
    type Links = crate::tests::HostLinks;
    type Clock = wz_runtime_posix::host::Clock;
    type Abi = wz_capi_port::PortCallbacks;
    type Row = DirectFace<Links, Clock, Abi>;
    let place = size_of::<registry::FacePlace<FaceRec<Clock, Links, Abi>>>();
    let row = size_of::<Row>();
    assert!(place > 0, "CONTROL: a place has bytes");
    assert_eq!(
        Session::<Links, Clock, Abi>::FACE_ROW_BYTES,
        row,
        "the block is the row"
    );
    let mut block = std::boxed::Box::<MaybeUninit<Row>>::new_uninit();
    let at = block.as_mut_ptr().cast::<Row>();
    // SAFETY: the row's place is the box's, aligned for a row; nothing is read.
    let locked = unsafe { Row::locked_at(at) } as usize;
    let start = at as usize;
    assert!(
        locked >= start && locked + place <= start + row,
        "the place lies inside its row"
    );
}

/// The leave to write is refused where a face's place is held and given where it holds no link,
/// whose face has no other writer. Turned red by a leave given past a held place, or refused past
/// an empty one, whose face's answers would then wait for a holder that is not there.
#[cfg(all(test, feature = "std", feature = "interest-answer", wz_place_waits))]
#[test]
fn a_held_place_gives_no_leave_to_write_and_an_empty_one_does() {
    type Sent = wz_runtime_coop::faces::SiteSend<
        'static,
        DirectLock,
        DirectParts<
            crate::tests::HostLinks,
            wz_runtime_posix::host::Clock,
            wz_capi_port::PortCallbacks,
        >,
    >;
    assert!(LinkWriter::of(&Lend::<Sent>::Held).is_none());
    assert!(LinkWriter::of(&Lend::<Sent>::Empty).is_some());
}

/// A row's first face is made in the row's front (`PeerRow::MADE_BYTES`), which is under a page:
/// its making writes nothing of what a dial, a link or a refusal of one leaves in the row, which
/// end it, so a row no link is placed in takes the page its front lies on and none for its end.
/// Turned red by a part a row's making writes declared after those, or by a making that writes one
/// of them.
#[cfg(all(test, feature = "std", any(feature = "listen", feature = "group")))]
#[test]
fn a_rows_making_writes_its_front_alone() {
    use core::mem::{offset_of, size_of, MaybeUninit};
    const LEFT: u8 = 0x5a;
    type Row = DirectFace<
        crate::tests::HostLinks,
        wz_runtime_posix::host::Clock,
        wz_capi_port::PortCallbacks,
    >;
    // An index of the compiler's, not an assertion: a form that fails it is refused as it is
    // checked, with the bytes its front comes to.
    #[allow(
        clippy::indexing_slicing,
        reason = "read by the compiler alone, whose refusal of the index states the bytes"
    )]
    const _: () = [(); 4096 + 1][Row::MADE_BYTES];
    let bytes = size_of::<Row>();
    let mut place = std::boxed::Box::<MaybeUninit<Row>>::new_zeroed();
    let at = place.as_mut_ptr().cast::<Row>();
    // SAFETY: the place is the box's, of a row's bytes, aligned for one and zero to the end of its
    // front; the row made there is read as bytes alone, those past its front written just before,
    // and never dropped: it holds no link, and so nothing to give back.
    let past = unsafe {
        at.cast::<u8>()
            .add(Row::MADE_BYTES)
            .write_bytes(LEFT, bytes - Row::MADE_BYTES);
        Row::init_at(
            NonNull::new_unchecked(at),
            1,
            #[cfg(any(feature = "listen", feature = "group"))]
            false,
            #[cfg(feature = "reassembly-router")]
            None,
        );
        wz_session_core::peer_row::PeerLocked::write_parts(Row::locked_at(at), false);
        core::slice::from_raw_parts(
            at.cast::<u8>().add(Row::MADE_BYTES),
            bytes - Row::MADE_BYTES,
        )
    };
    assert_eq!(
        past.iter().position(|byte| *byte != LEFT),
        None,
        "the making writes past its front of {} bytes",
        Row::MADE_BYTES
    );
    assert!(
        offset_of!(Row, body) >= Row::MADE_BYTES,
        "the rooms of a link end the row"
    );
}

/// A row's making leaves the rooms of its read half as they lie: the link's or the group's records,
/// but for the tag that says it holds none, and the column of its pump. In a row of zero bytes they
/// stay zero, whatever the frames of the making held, and so does the room lent a link's making.
/// Turned red by a read half made as a value and moved into the row, or by an empty value assigned
/// over the records, each of which brings the frame's bytes with it.
#[cfg(all(test, feature = "std", any(feature = "listen", feature = "group")))]
#[test]
fn a_rows_making_brings_no_byte_of_a_frame_into_its_read_half() {
    type Row = DirectFace<
        crate::tests::HostLinks,
        wz_runtime_posix::host::Clock,
        wz_capi_port::PortCallbacks,
    >;
    let mut place = std::boxed::Box::<MaybeUninit<Row>>::new_zeroed();
    let at = place.as_mut_ptr().cast::<Row>();
    wz_host_test_support::stack::paint();
    // SAFETY: the place is the box's, of a row's bytes, aligned for one; the row made there is
    // reached here alone, and never dropped: it holds no link, and so nothing to give back.
    let read = unsafe {
        Row::init_at(
            NonNull::new_unchecked(at),
            1,
            false,
            #[cfg(feature = "reassembly-router")]
            None,
        );
        &mut <CoopForm as LockForm>::get_mut(&mut (*at).slot).0
    };
    assert_eq!(first_byte_set(read.beside()), None, "the records' room");
    wz_host_test_support::stack::paint();
    read.beside_mut().link_place();
    assert_eq!(first_byte_set(read.beside()), None, "the room lent a link");
    assert_eq!(first_byte_set(&read.rx().held), None, "the column's room");
}

/// Where the first byte of `value` that is not zero lies in it.
#[cfg(all(test, feature = "std", any(feature = "listen", feature = "group")))]
fn first_byte_set<T>(value: &T) -> Option<usize> {
    // Read as a program's debugger reads them: the bytes a value leaves unwritten are what is asked.
    let from = core::ptr::from_ref(value).cast::<u8>();
    (0..core::mem::size_of::<T>()).find(|at| {
        // SAFETY: the byte lies in `value`, borrowed for the read, in memory made zero before.
        unsafe { from.add(*at).read_volatile() != 0 }
    })
}

/// The bytes of one row of the table of faces, by field, for the row to be made smaller where it
/// is largest: every place of the face table holds one, laid out at the open. Read with
/// `--ignored --nocapture`.
#[cfg(all(test, feature = "std", any(feature = "listen", feature = "group")))]
#[test]
#[ignore = "a measurement: prints the fields of a face's row"]
fn print_the_fields_of_a_face_row() {
    use core::mem::{offset_of, size_of};
    type Row = DirectFace<
        crate::tests::HostLinks,
        wz_runtime_posix::host::Clock,
        wz_capi_port::PortCallbacks,
    >;
    let mut fields = std::vec![
        ("row", offset_of!(Row, words.row)),
        ("slot (read half)", offset_of!(Row, slot)),
        ("site (send part)", offset_of!(Row, site)),
        ("owes", offset_of!(Row, words.owes)),
        ("session", offset_of!(Row, session)),
        ("read", offset_of!(Row, words.read)),
        ("gate", offset_of!(Row, words.gate)),
    ];
    #[cfg(feature = "threads")]
    fields.push(("actions_placed", offset_of!(Row, words.actions_placed)));
    #[cfg(wz_place_waits)]
    fields.push(("left", offset_of!(Row, words.left)));
    #[cfg(wz_put_marks)]
    fields.push(("put_holds", offset_of!(Row, words.put_holds)));
    #[cfg(feature = "router")]
    fields.push(("routed", offset_of!(Row, words.routed)));
    #[cfg(feature = "router")]
    fields.push(("gated", offset_of!(Row, words.gated)));
    #[cfg(wz_owners)]
    fields.push(("shares_port", offset_of!(Row, words.shares_port)));
    #[cfg(all(feature = "router", wz_router_resource_snapshot))]
    fields.push(("last_reading", offset_of!(Row, words.last_reading)));
    #[cfg(any(wz_face_places, wz_send_lock))]
    fields.push(("up_from_take", offset_of!(Row, words.up_from_take)));
    #[cfg(wz_kept_reports)]
    fields.push(("link_slot", offset_of!(Row, words.link_slot)));
    #[cfg(wz_plans)]
    fields.push(("legs (plans)", offset_of!(Row, words.legs)));
    fields.push(("due_word", offset_of!(Row, words.due_word)));
    fields.push(("body", offset_of!(Row, body)));
    fields.push(("group part", offset_of!(Row, group)));
    let mut block = std::boxed::Box::<core::mem::MaybeUninit<Row>>::new_uninit();
    let start = block.as_mut_ptr().cast::<Row>();
    // SAFETY: the row's place is the box's, aligned for a row; nothing is read.
    let locked = unsafe { Row::locked_at(start) } as usize - start as usize;
    fields.push(("locked (the face's place)", locked));
    fields.sort_by_key(|(_, at)| *at);
    let total = size_of::<Row>();
    std::println!("face row: {total} B");
    #[cfg(feature = "group")]
    std::println!(
        "group row: {} B",
        size_of::<
            super::group::GroupSlot<
                SinkOf<crate::tests::HostLinks>,
                wz_runtime_posix::host::Clock,
                GroupOf<crate::tests::HostLinks>,
                wz_capi_port::PortCallbacks,
            >,
        >()
    );
    for (index, (name, at)) in fields.iter().enumerate() {
        let end = fields.get(index + 1).map_or(total, |(_, next)| *next);
        std::println!("{name:<24} at {at:>6} {:>7} B", end - at);
    }
    assert!(fields.iter().all(|(_, at)| *at <= total));
    type Locked = wz_session_core::peer_row::PeerLocked<
        FaceRec<
            wz_runtime_posix::host::Clock,
            crate::tests::HostLinks,
            wz_capi_port::PortCallbacks,
        >,
    >;
    let mut parts = std::vec![
        ("id", offset_of!(Locked, id)),
        ("life", offset_of!(Locked, life)),
        ("row", offset_of!(Locked, row)),
        ("told", offset_of!(Locked, told)),
        ("up", offset_of!(Locked, up)),
        ("held", offset_of!(Locked, held)),
        ("dial", offset_of!(Locked, dial)),
        ("link", offset_of!(Locked, link)),
        ("replay", offset_of!(Locked, replay)),
        ("facts", offset_of!(Locked, facts)),
        ("ingress", offset_of!(Locked, ingress)),
        ("lost", offset_of!(Locked, lost)),
    ];
    parts.sort_by_key(|(_, at)| *at);
    let total = size_of::<Locked>();
    std::println!("the locked part: {total} B");
    for (index, (name, at)) in parts.iter().enumerate() {
        let end = parts.get(index + 1).map_or(total, |(_, next)| *next);
        std::println!("{name:<24} at {at:>6} {:>7} B", end - at);
    }
    let held = [
        (
            "read slot",
            size_of::<
                RowSlot<
                    crate::tests::HostLinks,
                    wz_runtime_posix::host::Clock,
                    wz_capi_port::PortCallbacks,
                >,
            >(),
        ),
        ("face row", size_of::<registry::FaceRow>()),
        #[cfg(feature = "connectivity")]
        ("link row", size_of::<wz_session_core::face::FaceLinkRow>()),
        #[cfg(feature = "connectivity")]
        ("end names", size_of::<wz_session_core::face::EndNames>()),
        #[cfg(feature = "connectivity")]
        ("up facts", size_of::<super::UpFacts>()),
        #[cfg(feature = "told-link-facts")]
        (
            "snapshot facts",
            size_of::<wz_session_core::face::SnapshotFacts>(),
        ),
    ];
    for (name, bytes) in held {
        std::println!("{name:<24} {bytes:>7} B");
    }
    std::println!("a row's front: {} B", Row::MADE_BYTES);
    std::println!(
        "the read half's column: {} B",
        size_of::<
            Column<
                crate::tests::HostLinks,
                wz_runtime_posix::host::Clock,
                wz_capi_port::PortCallbacks,
            >,
        >()
    );
}

/// A walk of the rows reads a face's marks off its read half.
#[cfg(any(feature = "listen", feature = "group"))]
impl<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks> RowMarks
    for DirectWords<L, C, Abi>
{
    type Word = ReadWord;

    #[inline(always)]
    fn marks(&self) -> &FaceMarks<ReadWord> {
        &self.read.marks
    }
}

/// The rows of the faces in the blocks of the face table's span, none made: one in each of the
/// `count` blocks that lie from `first`, `stride` bytes apart. What the open holds until it makes
/// the table (`with_dial_row`).
///
/// # Safety
/// The blocks are the ones the open laid out for its plan's sets, each of at least
/// `Session::FACE_ROW_BYTES` bytes, aligned to the arena and zero; the arena outlives the table
/// made over them, and only that table reaches a row's bytes but its locked part, which only the
/// session's table of faces reaches.
#[cfg(wz_face_spans)]
pub(super) unsafe fn placed_face_rows<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    (first, stride, count): (NonNull<u8>, usize, usize),
) -> UnmadeFaceSlots<L, C, Abi> {
    debug_assert!(
        stride >= Session::<L, C, Abi>::FACE_ROW_BYTES || count == 0,
        "a block holds its face's row"
    );
    // SAFETY: the caller's contract: each block is its face's row, aligned for the row, apart from
    // the next block.
    unsafe { UnmadeFaceSlots::<L, C, Abi>::over(first, stride, count) }
}

/// The rows in the blocks the open laid out for the face table (`FaceSlots`), none made in a
/// session that does not dial (`dials`), and the dial role's alone in one that does: its face in
/// the row `0`, with a Router of its own under `policy` where
/// faces hold one (`reassembly-router`), staging its chains as `chains` says. Each other row's
/// face is made where its row lies at its place's first face or its group's join
/// (`make_face_row`), so the open writes no row but the dial role's and a page of rows no face
/// took stays unwritten.
#[cfg(wz_face_spans)]
pub(super) fn with_dial_row<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    rows: UnmadeFaceSlots<L, C, Abi>,
    dials: bool,
    #[cfg(feature = "reassembly-router")] policy: &SessionPolicy,
    #[cfg(feature = "reassembly-router")] chains: &ChainSource,
) -> FaceSlots<L, C, Abi> {
    let table = rows.rows();
    if !dials {
        return table;
    }
    #[cfg(feature = "reassembly-router")]
    let router = chain_router(policy, chains);
    // SAFETY: `init_at` leaves a whole face in the row it is handed, which the table keeps where
    // it lies until it is dropped; no other make runs at the open.
    let dial = unsafe {
        table.made(0, |place| {
            DirectFace::<L, C, Abi>::init_at(
                place,
                0,
                true,
                #[cfg(feature = "reassembly-router")]
                router,
            )
        })
    };
    debug_assert!(
        dial.is_some(),
        "a table of one row at least holds the dial role's"
    );
    table
}

/// The face of the face table's row `at` of `rows`, made where the row holds none yet, where its
/// row lies in the session's arena; with the Router `router` makes where faces hold one, kept where
/// it lies for every face of its place after. The dial role's row, of a session that dials, is made
/// at the open (`with_dial_row`). `None` past the rows the open lent, which a face's take answers
/// as a face past `max_faces` and a group's join as memory the open cannot be given. Asked under
/// the session's lock, where a face or a group is given its row, so no two makes run at once.
#[cfg(any(feature = "listen", feature = "group"))]
fn make_face_row<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    rows: &DirectRows<L, C, Abi>,
    at: usize,
    #[cfg(feature = "reassembly-router")] router: impl FnOnce() -> Option<SessionReassembly>,
) -> Option<&DirectFace<L, C, Abi>> {
    // SAFETY: `init_at` leaves a whole face where the row hands it, kept there until the table is
    // dropped; the session's lock lets one make run at a time.
    unsafe {
        rows.store().made(at, |place| {
            DirectFace::<L, C, Abi>::init_at(
                place,
                at,
                false,
                #[cfg(feature = "reassembly-router")]
                router(),
            );
        })
    }
}

/// The faces, made in `at`: the dial role's with `router` where its row lies inline, or the rows
/// `rows` the open lent (`with_dial_row`).
///
/// # Safety
/// `at` is valid for writes of the table and aligned for it, and what it held is overwritten
/// without being dropped. The faces are not moved from `at` until they are dropped there.
pub(super) unsafe fn init_face_rows<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    at: NonNull<DirectRows<L, C, Abi>>,
    #[cfg(all(
        not(any(feature = "listen", feature = "group")),
        feature = "reassembly-router"
    ))]
    router: Option<SessionReassembly>,
    #[cfg(any(feature = "listen", feature = "group"))] rows: FaceSlots<L, C, Abi>,
) {
    // SAFETY: `at` is valid for writes of the table that stays there (the caller's contract), and
    // the store is written whole: inline, an array of one face laid out as the face; else the
    // open's rows.
    unsafe {
        PumpRows::init_at(at, |store| {
            #[cfg(not(any(feature = "listen", feature = "group")))]
            DirectFace::init_at(
                store.cast::<DirectFace<L, C, Abi>>(),
                0,
                #[cfg(feature = "reassembly-router")]
                router,
            );
            #[cfg(any(feature = "listen", feature = "group"))]
            store.as_ptr().write(rows);
        });
    }
}

/// The places of the session's table of faces where the build holds its dial role's face alone:
/// the locked part of the one row the engine's place holds inline, named before the row is written
/// (`init_face_rows`).
///
/// # Safety
/// `engine_at` is the engine's place, aligned for an engine, which stays where it is while the
/// table stands.
#[cfg(not(any(feature = "listen", feature = "group")))]
pub(super) unsafe fn inline_face_places<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    engine_at: *mut Session<L, C, Abi>,
) -> registry::FacePlaceStore<FaceRec<C, L, Abi>> {
    // SAFETY: the caller's contract: each place is named, not read, inside the engine's place; the
    // one row lies there, aligned for a row, for as long as the engine does.
    unsafe {
        let rows =
            PumpRows::store_at(
                NonNull::new_unchecked(core::ptr::addr_of_mut!((*engine_at).direct))
                    .cast::<DirectRows<L, C, Abi>>(),
            );
        wz_session_core::peer_row::PeerRow::locked_places(
            rows.cast(),
            core::mem::size_of::<DirectFace<L, C, Abi>>(),
            1,
        )
    }
}

/// What a read's steps of its links came to, the most any step came to, which the read returns
/// (`Session::read_took`): empty where the engine's threads read, as no program's read asks it.
#[derive(Clone, Copy)]
pub(crate) struct Took(#[cfg(not(feature = "threads"))] super::ReadTook);

impl Took {
    /// A read that took nothing.
    #[cfg(not(feature = "threads"))]
    const NONE: Self = Self(super::ReadTook::Nothing);
    #[cfg(feature = "threads")]
    const NONE: Self = Self();

    /// A step of a link that took `units` of its input, `datagrams` whether the link carries
    /// datagrams, asked only of a step that took none (`ReadTook::of_step`).
    #[inline(always)]
    fn of_step(units: usize, datagrams: impl FnOnce() -> bool) -> Self {
        #[cfg(not(feature = "threads"))]
        {
            Self(super::ReadTook::of_step(units, datagrams))
        }
        #[cfg(feature = "threads")]
        {
            let _ = (units, datagrams);
            Self()
        }
    }

    /// These and `other`: the most either came to.
    #[inline(always)]
    fn and(&mut self, other: Self) {
        #[cfg(not(feature = "threads"))]
        {
            self.0 = self.0.max(other.0);
        }
        #[cfg(feature = "threads")]
        let _ = other;
    }

    /// What the read came to.
    #[cfg(not(feature = "threads"))]
    pub(super) fn read(self) -> super::ReadTook {
        self.0
    }
}

/// How many links a step's report tells of `links` that are up: as many as its field counts.
#[cfg(any(feature = "group", not(any(feature = "listen", feature = "group"))))]
fn told_links(links: usize) -> u16 {
    u16::try_from(links).unwrap_or(u16::MAX)
}

/// The `read` of a caller that takes a read beside another's as one that took nothing: the read
/// task's, the open's and the program's `zp_read`. A step is told of it (`Session::step_once`).
pub(super) fn took_nothing(read: Result<Took, StepRefused>) -> Result<Took, SessionClosed> {
    match read {
        Ok(took) => Ok(took),
        Err(StepRefused::ReadUnderWay) => Ok(Took::NONE),
        Err(_) => Err(SessionClosed),
    }
}

/// What a read's walk of the rows carries from row to row, and what their turns came to
/// (`Session::row_turn`).
struct RowWalk {
    /// The time the read's wait made no wait for, which the first group whose receive waits takes
    /// (`wz_session_core::group_step::GroupStep::waits_until`).
    #[cfg(feature = "group")]
    awaited_us: Option<u64>,
    /// Whether the walk is the seat's, which gives a group's row to a thread of the read team
    /// where it may go (`Session::gives_group`).
    #[cfg(all(wz_owners, feature = "group"))]
    gives: bool,
    /// Whether the last turn gave its row so: that thread turns the row from here on.
    #[cfg(all(wz_owners, feature = "group"))]
    gave: bool,
    /// The clock as the last look of a turn, or a group's turn, read it, in microseconds: `None`
    /// where each turn was a step with no look.
    #[cfg(any(feature = "listen", feature = "group"))]
    looked_us: Option<u64>,
    /// What the rows' steps came to.
    took: Took,
}

impl RowWalk {
    /// A walk that looked at no face yet, `awaited_us` left to its groups by the read's wait.
    const fn new(#[cfg(feature = "group")] awaited_us: Option<u64>) -> Self {
        Self {
            #[cfg(feature = "group")]
            awaited_us,
            #[cfg(all(wz_owners, feature = "group"))]
            gives: false,
            #[cfg(all(wz_owners, feature = "group"))]
            gave: false,
            #[cfg(any(feature = "listen", feature = "group"))]
            looked_us: None,
            took: Took::NONE,
        }
    }
}

/// What the look at a face's life leaves to its caller (`Session::look_life`), which carries it out
/// once the session's lock is let go of.
struct LifeLooked {
    /// The session ended at the look.
    ended: bool,
    /// The link is owed a turn of its replay: brought up by this look, or its paced turn due.
    replays: bool,
    /// The look brought the link up.
    brought_up: bool,
    /// The look found the group joined, which is asked what a new link is.
    #[cfg(feature = "group")]
    group_up: bool,
    /// The life settled with no link (`settled_without_link`).
    #[cfg(feature = "listen")]
    settled: bool,
}

/// What the session's bookkeeping left to carry out once its lock is let go of
/// (`Session::serve_session`): the session's own work, which no face's look carries.
#[cfg(any(feature = "listen", feature = "group"))]
struct SessionServed {
    /// The program calls it left, made with no lock held (`Session::make_seat_calls`).
    calls: SeatCalls,
    /// Whether a port is to be asked for a connection (`Session::accept_links`).
    #[cfg(feature = "listen")]
    accepts: bool,
    /// Whether the session's gossip owes the session's turn anything (`EngineHalf::gossip_owes`,
    /// `Session::carry_gossip`).
    #[cfg(feature = "gossip")]
    gossip: bool,
    /// What the engine's router is owed (`Session::carry_router`).
    #[cfg(feature = "router")]
    router: super::router_role::RouterTurn,
}

/// The gets the session's bookkeeping ended, as it leaves them to the thread that makes its calls:
/// taken by its own hold (`Session::ended_gets`), as that thread hands them out.
#[cfg(all(any(feature = "listen", feature = "group"), not(wz_owners)))]
type SeatGets = Option<EndedGets>;
/// Whether the session's bookkeeping left gets it ended (`SessionTables::leave_ended_gets`) to the
/// thread that makes its calls, the seat's or an owner of the pool, which takes every one left as
/// it makes them (`SessionTables::take_left_gets`): two passes' ends may wait for one owner.
#[cfg(all(any(feature = "listen", feature = "group"), wz_owners))]
type SeatGets = bool;

/// The program calls the session's bookkeeping left to make once its lock is let go of
/// (`Session::make_seat_calls`): what the seat hands an owner to make where the session's
/// faces go to the pool's owners (`owners::Owners::owe`).
#[cfg(any(feature = "listen", feature = "group"))]
#[derive(Clone, Copy, Default)]
pub(super) struct SeatCalls {
    /// A lost link's tokens to retract (`Session::hand_lost_tokens`).
    #[cfg(feature = "liveliness")]
    pub(super) lost_tokens: bool,
    /// Gets that ended (`Session::end_gets`).
    pub(super) gets_ended: SeatGets,
    /// Matching verdicts that moved (`Session::tell_matching`).
    pub(super) matching: bool,
    /// The columns to be told of room for a get, and whether none came in time
    /// (`Session::tell_get_room`).
    #[cfg(all(feature = "advanced", feature = "query"))]
    pub(super) get_room: Option<bool>,
    /// The reading the periodic jobs are due by (`Session::run_due_tickers`).
    pub(super) jobs_due_ms: Option<u64>,
}

#[cfg(all(wz_owners, any(feature = "listen", feature = "group")))]
impl SeatCalls {
    /// Whether no call is left.
    fn is_empty(&self) -> bool {
        #[cfg(feature = "liveliness")]
        if self.lost_tokens {
            return false;
        }
        #[cfg(all(feature = "advanced", feature = "query"))]
        if self.get_room.is_some() {
            return false;
        }
        !(self.gets_ended || self.matching || self.jobs_due_ms.is_some())
    }

    /// These calls and `more`, each made once, the jobs by the later reading.
    fn with(self, more: Self) -> Self {
        Self {
            #[cfg(feature = "liveliness")]
            lost_tokens: self.lost_tokens || more.lost_tokens,
            gets_ended: self.gets_ended || more.gets_ended,
            matching: self.matching || more.matching,
            // Room that came is told before a wait that ended without it.
            #[cfg(all(feature = "advanced", feature = "query"))]
            get_room: self.get_room.into_iter().chain(more.get_room).min(),
            jobs_due_ms: self.jobs_due_ms.max(more.jobs_due_ms),
        }
    }
}

/// The I/O of the read's look at a face's life (`SessionState::look`, which lends it the session's
/// state at each call, the engine's half among it): the engine, the face and its read slot.
struct DirectIo<
    'a,
    'p,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    engine: &'a Session<L, C, Abi>,
    face: &'p DirectFace<L, C, Abi>,
    slot: &'a mut RowRead<L, C, Abi>,
    /// The face's send place held for a placing of a link, taken by the placing's own try, which
    /// waits for nothing (`Session::begin_handshake`); none in a close the program asks or a
    /// group's look.
    #[cfg(wz_place_waits)]
    placing: &'a mut Option<DirectPlacing<'p, L, C, Abi>>,
    /// The send place of the face the row's link joined, held from before the session's lock
    /// until the link left the face's links (`Session::lock_parting`); none where the row joined
    /// no face.
    #[cfg(wz_joins_apart)]
    joined_to: &'a mut Option<JoinedHold<'p, L, C, Abi>>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    FaceIo<StateParts<L, C, Abi>> for DirectIo<'_, '_, L, C, Abi>
{
    const TAKES_FACES: bool = cfg!(feature = "listen");

    fn now_us(&mut self, state: &EngineState<L, C, Abi>) -> u64 {
        state.engine.now_us()
    }

    /// A dial the life gave up on before the network answered it names the endpoint the look
    /// keeps refused for want of an answer in time, as a build whose links are tasks names it.
    fn give_up_dial(
        &mut self,
        state: &mut EngineState<L, C, Abi>,
        at: usize,
        row: usize,
    ) -> Option<EndpointAt> {
        // A join the program did not answer in time is let go of, as a dial is.
        #[cfg(feature = "group")]
        if self.is_group() {
            self.drop_join(state);
            return Some(EndpointAt::Unnamed);
        }
        // A lookup given up found no node in time: its row is kept refused as such, not as a dial
        // the network did not answer.
        #[cfg(feature = "lookup-walk")]
        if at == 0
            && row == 0
            && state
                .engine
                .lookup
                .as_mut()
                .is_some_and(crate::look_up::Lookup::give_up)
        {
            keep_refusal(state, at, EndpointAt::Dial(row), Refusal::NoNodeFound);
            return None;
        }
        state
            .engine
            .transport
            .links
            .end_dial(&mut state.faces, at, row)
    }

    /// Why the handshake ended is read off its link before the link goes; the record lets go of
    /// the link while the place still holds its parts, so what the link's session counted is read
    /// through the place as it goes.
    fn end_handshake(
        &mut self,
        state: &mut EngineState<L, C, Abi>,
        at: usize,
        _row: usize,
    ) -> Refusal {
        // A join whose first JOIN did not leave: its link did not open.
        #[cfg(feature = "group")]
        if self.is_group() {
            self.end_join(state, at);
            return Refusal::GroupLinkDidNotOpen;
        }
        // How the handshake ended is read off the session's one record of why its link ended,
        // which the session keeps and the face's view of the link does not; a link no session was
        // written for was told no end.
        let loss = records_of(self.slot).map_or(
            wz_session_core::transport_refusal::HandshakeLoss::Unanswered,
            |records| records.actions.handshake_loss(),
        );
        let why = state
            .engine
            .transport
            .end_handshake(&mut state.faces, at, loss);
        self.face.drop_recorded_link(
            state,
            self.slot,
            #[cfg(wz_place_waits)]
            self.placing.as_mut(),
        );
        why
    }

    /// What the link says of its peer is read off the read's own handle on its actions, with
    /// nothing of the face's send place lent.
    // Out of line, for the stack, as `Self::join`: the peer's facts lie in this frame.
    #[inline(never)]
    fn bring_up(&mut self, state: &mut EngineState<L, C, Abi>, at: usize, now_us: u64) {
        // A group is a transport of the session's once joined, and has no peer of its own to
        // bring up: each member comes up as it is heard.
        #[cfg(feature = "group")]
        if self.is_group() {
            state.engine.link_came_up = true;
            return;
        }
        // A link to a peer another face is up to joins that face, or is closed, and is no face of
        // its own either way.
        #[cfg(wz_face_joins)]
        if self.join_held_face(state, at) {
            return;
        }
        if let Some(records) = records_of(self.slot) {
            // The program's open window is the link's too, before its replay is sent. The step of
            // the window writes the word and then reads the faces, under the session's lock or,
            // where each face's place is a lock, after a fence with nothing of the session held
            // (`Session::window_step`): the fence here, after the link was placed and its
            // session established, has the step find the link or this read find its word.
            crate::atomic::fence(Ordering::SeqCst);
            if self.engine.batching.load(Ordering::SeqCst) {
                // A start opens the window and sends nothing, so it has no loss to answer.
                let _ = records.actions.batch_start();
            }
            // The window the session's senders pace is the link's from its first send, its replay
            // among them (`Session::pace_batches`).
            #[cfg(feature = "lease-beside-read")]
            if let Some(wake) = &state.engine.paced_wake {
                records
                    .actions
                    .pace_link_window(alloc::sync::Arc::clone(wake));
            }
            // The transport the admin space's registry counts the link under, labelled by the
            // link's session as every host's registry labels one, before the link is told up.
            #[cfg(all(feature = "transport-stats", feature = "admin-space"))]
            if let Some(stats) = state.engine.face_stats.as_mut() {
                stats.opened(at, now_us / 1000, |registry| {
                    records.actions.open_stats_transport(registry)
                });
            }
            // The facts keep the generation the link's placing wrote in the row.
            #[cfg(feature = "queryable")]
            let generation = self.face.generation();
            state.bring_up_with(at, now_us, |apart| {
                records.up_facts(
                    #[cfg(feature = "queryable")]
                    generation,
                    apart,
                )
            });
            // Named by now, under the lock a take keeps a put for the link under.
            #[cfg(wz_kept_reports)]
            if let Some(place) = state.faces.face(at) {
                self.face
                    .words
                    .link_slot
                    .tell(super::link_sets::face_link(&place.row));
            }
            // The lease task of the link's path owes it a turn before its first tick ends.
            #[cfg(feature = "link-tasks")]
            self.engine.ring_path_leases(at);
        }
    }

    /// A face taken beside the dial role's goes with its link: what its place held first, then
    /// its record and its tables. A build that takes no face beside the dial role's takes none
    /// out (`Self::TAKES_FACES`).
    fn take_out(&mut self, state: &mut EngineState<L, C, Abi>, at: usize) {
        #[cfg(feature = "listen")]
        {
            self.engine.direct.hold_face(at, false);
            // The record lets go of the link first, so what its session counted is retired
            // through the actions before the place's parts drop them.
            state
                .engine
                .transport
                .links
                .put_link(&mut state.faces, at, Link::Idle);
            self.face.clear(self.slot, PlaceKey::under(state));
            state.remove_face(at);
        }
        #[cfg(not(feature = "listen"))]
        let _ = (state, at);
    }

    fn begin_handshake(&mut self, state: &mut EngineState<L, C, Abi>, _at: usize) -> LinkInput {
        #[cfg(feature = "group")]
        if self.is_group() {
            return self.open_join();
        }
        self.engine.begin_handshake(
            self.face,
            state,
            self.slot,
            #[cfg(wz_place_waits)]
            self.placing,
        )
    }

    fn dial(&mut self, state: &mut EngineState<L, C, Abi>, at: usize, row: usize) -> LinkInput {
        if let Some(refused) = self.engine.dial_refused(state, at, row) {
            return refused;
        }
        #[cfg(feature = "group")]
        if self.is_group() {
            return self.join(state, at);
        }
        #[cfg(wz_place_waits)]
        {
            self.engine.dial_in_room(self.face, state, row)
        }
        #[cfg(not(wz_place_waits))]
        {
            self.face.dial_row(state, row)
        }
    }

    // Out of line, for the stack, as `Self::join`: the settings read lie in this frame.
    #[cfg(feature = "link-settings")]
    #[inline(never)]
    fn life_times(
        &mut self,
        state: &EngineState<L, C, Abi>,
        _at: usize,
        row: usize,
    ) -> wz_session_core::link_settings::LifeTimes {
        #[cfg(feature = "group")]
        if self.is_group() {
            return self.join_times(state);
        }
        let transport = &state.engine.transport;
        // The node the dial is made for, as its link's handshake is told it (`Session::made_on`).
        let node = state.engine.found_node();
        transport.life_times(transport.endpoints.dial_text(row), node.as_ref())
    }

    #[cfg(feature = "connectivity")]
    fn departure(&mut self, state: &mut EngineState<L, C, Abi>, at: usize) -> LinkInput {
        departure_of(state, at)
    }
}

/// A read's look and a row's close (`Session::close_row`) lose a face's link by the one body every
/// loss of a link runs (`FaceLinks::lose_face_link`).
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    LoseIo<StateParts<L, C, Abi>> for DirectIo<'_, '_, L, C, Abi>
{
    fn lose(&mut self, state: &mut EngineState<L, C, Abi>, at: usize, _ends_session: bool) {
        // A close left the group before it closes the row (`Session::leave_group_rows`).
        #[cfg(feature = "group")]
        if self.is_group() {
            if !state.engine.released {
                self.end_join(state, at);
            }
            return;
        }
        #[cfg(test)]
        self.engine
            .takes
            .links_lost_by_lives
            .fetch_add(1, Ordering::Relaxed);
        // The lost link's chains end with it.
        self.slot.rx_mut().end_link_chains();
        // The router retires a face it holds after this look, with the link gone: what the link
        // counted is kept for that retiring.
        #[cfg(all(feature = "router", wz_router_resource_snapshot))]
        if self.face.routed().load(Ordering::Relaxed) {
            if let Some(records) = records_of(self.slot) {
                self.face.keep_reading(records.actions.message_reading());
            }
        }
        // A link that joined another face leaves that face's links, and was no face of its own.
        #[cfg(wz_face_joins)]
        if self.face.joined() {
            // Read off the link's actions before they go.
            #[cfg(feature = "connectivity")]
            let cause = end_cause_of(self.slot);
            #[cfg(wz_joins_apart)]
            debug_assert!(
                self.joined_to
                    .as_ref()
                    .is_some_and(|(row, _)| core::ptr::eq(*row, self.face.kernel_row())),
                "a joined link leaves its face with the face's place free"
            );
            // A close that found the face's place held was left here, where it is held: told
            // while the link is still one of the face's, so its Close says what it leaves.
            #[cfg(wz_joins_apart)]
            if self.face.words.close_left.swap(false, Ordering::AcqRel) {
                if let Some(records) = records_of(self.slot) {
                    records.actions.end_link_beside_others(
                        wz_session_core::close_reason::CloseReason::Generic,
                    );
                }
            }
            let deleted = records_of(self.slot).is_some_and(|records| {
                records.actions.del_link(&records.actions.link);
                records.actions.transport_deleted()
            });
            // The link is out of the face's links: the face's place goes, so the parts the link
            // left are paid once it was free after (`Session::pay_joined`), as with no hold.
            #[cfg(wz_joins_apart)]
            drop(self.joined_to.take());
            #[cfg(all(test, feature = "std", wz_joins_apart, wz_face_places))]
            self.engine.takes.before_joined_payment();
            let face_row = self.face.kernel_row();
            state
                .engine
                .transport
                .links
                .put_link(&mut state.faces, at, Link::Idle);
            // Counted against `max_links` no more.
            self.face.words.joined_taken.store(false, Ordering::Release);
            // The face's sends resolve the link under the face's place, not this row's: where that
            // place is a lock of its own, the parts go once it was free after the link left the
            // face (`Session::pay_joined`, below), and the row's take-out leaves them
            // (`DirectFace::let_go`). The pump is the row's own, and goes now.
            #[cfg(wz_joins_apart)]
            {
                self.face.drop_pump(self.slot);
                // Forgotten here, by the read: the payer of the parts may be another thread.
                self.face.forget_link(self.slot);
            }
            #[cfg(not(wz_joins_apart))]
            self.face.drop_recorded_link(
                state,
                self.slot,
                #[cfg(wz_place_waits)]
                self.placing.as_mut(),
            );
            // The last link of a face that lost its own goes, and the face with it: its look reads
            // its link ended.
            let ends_face = face_row.words.joined_links.fetch_sub(1, Ordering::AcqRel) == 1
                && face_row.words.carried.swap(false, Ordering::AcqRel);
            #[cfg(feature = "connectivity")]
            state.joined_link_lost(at, face_row.at(), ends_face, cause);
            if ends_face {
                face_row.words.owes.end_link();
                self.engine.arm_life(face_row, state.engine.now_us());
            } else if deleted {
                // A Close of the session read on this link deleted the whole transport: the face's
                // own link takes the deletion at its pump's next step (`take_transport_deleted`),
                // made now rather than at its due, which no input of its own may bring, and the
                // face goes with it (`DirectFace::carry_over`).
                self.engine.arm_pump_earlier(face_row, 0);
                #[cfg(wz_owners)]
                self.engine.wake_owner(face_row.at());
            }
            // Last: the parts may hold the face's last hold of its kernel, which their drop lets
            // go of.
            #[cfg(wz_joins_apart)]
            self.engine.pay_joined(self.face, state);
            return;
        }
        #[cfg(wz_face_joins)]
        self.end_joined_links(state);
        // The transport the admin space's registry counts the link under keeps what the link
        // counted as it went, read off the read's own handle before the slot lets go of it.
        #[cfg(all(feature = "transport-stats", feature = "admin-space"))]
        {
            let now_ms = state.engine.now_us() / 1000;
            if let Some(stats) = state.engine.face_stats.as_mut() {
                let last = records_of(self.slot).map(|records| {
                    records.actions.close_stats_links();
                    records.actions.stats_metrics()
                });
                stats.closed(at, last, now_ms);
            }
        }
        if let Some(id) = self.face.face_id(state) {
            // Read off the read's own handle on the link's actions, which the slot lets go of
            // below: the face holds no wire to read it from.
            // A get whose last leg the face held ended with it: the look that lost the link
            // reads it as its hold ends and hands it out after (`Session::look`).
            let cause = end_cause_of(self.slot);
            // A link the program's close ended was not lost by its peer or its stack: no loss is
            // counted or logged. The close tells so under the lock it drained the links under,
            // before any row's close reads it (`EngineHalf::released`).
            if !state.engine.released {
                #[cfg(test)]
                self.engine
                    .takes
                    .losses_noted
                    .fetch_add(1, Ordering::Relaxed);
                state.note_link_lost(at, cause);
            }
            // The face's facts go with its link: what its queries left owed is sent on no link
            // the row holds from here (`DirectWords::generation`).
            #[cfg(feature = "queryable")]
            self.face.words.generation.store(0, Ordering::Relaxed);
            state.lose_face_link(at, id, cause, closed_whole_of(self.slot));
            state
                .engine
                .transport
                .links
                .put_link(&mut state.faces, at, Link::Idle);
        }
        self.face.drop_recorded_link(
            state,
            self.slot,
            #[cfg(wz_place_waits)]
            self.placing.as_mut(),
        );
    }
}

/// A row's close lets go of the dial under way of its face, or of the record's link, as a link
/// put over them lets go of them; the row's parts follow once the look is done
/// (`Session::close_row`).
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    LetGoIo<StateParts<L, C, Abi>> for DirectIo<'_, '_, L, C, Abi>
{
    fn let_go(&mut self, state: &mut EngineState<L, C, Abi>, at: usize) {
        // A group's join goes with the row's pump (`DirectFace::let_go`).
        #[cfg(feature = "group")]
        if self.is_group() {
            return;
        }
        state
            .engine
            .transport
            .links
            .put_link(&mut state.faces, at, Link::Idle);
    }
}

/// The I/O of the life of a group's face, whose dial joins the group and whose handshake is the
/// join's first JOIN leaving. Each is asked with the row's send place held by the look, so what a
/// join holds of the stack's goes and comes while no send reaches it.
#[cfg(feature = "group")]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    DirectIo<'_, '_, L, C, Abi>
{
    /// Whether the face looked at is a group's.
    fn is_group(&self) -> bool {
        self.face.words.read.marks.kind() == RowKind::Group
    }

    /// Join the group of the face at `at` into its row: what the stack's answer is to the life
    /// (`join_answered`), a refusal of the stack's kept in the face. One a retry would meet again
    /// ends the open's retry: a group on the port of another is refused for as long as that other
    /// is joined, and a row or a member table that takes no join takes none later.
    // Out of line, for the stack: the join's parameters and the stack's answer lie in this frame,
    // not in the frame of the look a link's dial and its placing run under.
    #[inline(never)]
    fn join(&mut self, state: &mut EngineState<L, C, Abi>, at: usize) -> LinkInput {
        let (Some(row), Some(id)) = (
            super::group::group_row(at),
            state.faces.get(at).map(|place| place.id),
        ) else {
            return LinkInput::DialRefused;
        };
        let face = self.face;
        let wake = self.engine.row_wake(face);
        #[cfg(wz_place_waits)]
        let placing = &mut *self.placing;
        let joined = state.join_group(
            HeldFace::new(at, id),
            row,
            &mut self.slot.rx_mut().group_column(face),
            |state, group, sender, params| {
                place_group_link(
                    face,
                    #[cfg(wz_place_waits)]
                    placing,
                    state,
                    sender,
                    params,
                    |actions| group.send_part(actions, wake),
                )
            },
        );
        let Err(why) = joined else {
            return join_answered(
                state,
                self.face,
                self.slot,
                #[cfg(wz_place_waits)]
                self.placing.as_mut(),
            );
        };
        let retries = matches!(&why, TransportRefusal::Group(refused)
            if refused.why.retries()
                && matches!(refused.why, Refusal::Link(link)
                    if link != wz_session_core::transport_refusal::LinkOpenError::GroupPortShared));
        if let Some(place) = state.faces.get_mut(at) {
            place.up.refusal.put(why);
            if !retries {
                place.life.end_retry();
            }
        }
        LinkInput::DialRefused
    }

    /// Open the session of the join the row holds, whose next step sends its first JOIN.
    // Out of line, as `Self::join`.
    #[inline(never)]
    fn open_join(&mut self) -> LinkInput {
        let (rx, beside) = self.slot.parts_mut();
        let Some(pump) = rx.pump_mut() else {
            return LinkInput::HandshakeRefused(Refused::Endpoint);
        };
        pump.open_join(ValuePlace::new(beside.group_place())).keep();
        // SAFETY: the records were written whole at their place, and nothing wrote the row since.
        unsafe { beside.hold_group() };
        LinkInput::HandshakeBegun
    }

    /// Read the end of the join's session and let the join go, before the group is joined again.
    fn end_join(&mut self, state: &mut EngineState<L, C, Abi>, at: usize) {
        let now_us = state.engine.now_us();
        state.read_group_end(at, now_us);
        self.drop_join(state);
    }

    /// Let go of the join the row holds.
    fn drop_join(&mut self, state: &EngineState<L, C, Abi>) {
        let_go_join(
            state,
            self.face,
            self.slot,
            #[cfg(wz_place_waits)]
            self.placing.as_mut(),
        );
    }

    /// What the group's endpoint states of its joins apart from the session's
    /// (`link-settings`): the bound of a join and its first JOIN is read with `group-join-retry`
    /// alone, without which a join is waited for with no deadline.
    #[cfg(feature = "link-settings")]
    fn join_times(
        &self,
        state: &EngineState<L, C, Abi>,
    ) -> wz_session_core::link_settings::LifeTimes {
        let stated = super::group::group_row(self.face.at())
            .and_then(|row| groups_of(&state.faces).plan(row))
            .map_or_else(Default::default, |plan| plan.stated().life_times());
        #[cfg(not(feature = "group-join-retry"))]
        let stated = {
            let mut stated = stated;
            stated.handshake_ms = None;
            #[cfg(feature = "link-times")]
            {
                stated.attempt_ms = None;
            }
            stated
        };
        stated
    }
}

/// The join of a link to a face of the session up to its peer (`wz_face_joins`).
#[cfg(wz_face_joins)]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    DirectIo<'_, '_, L, C, Abi>
{
    /// What a link whose handshake completed at this end comes to, where the session runs the
    /// multilink extension (`CoopConfig::max_links`) and another face is up to the link's peer:
    /// it joins that face, as upstream's transport adds a link to the transport it holds to the
    /// peer (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `async fn init_existing_transport_unicast(`), or it is closed with why. Either way it is no
    /// face of its own: `true`. `false` where the session runs no extension or no other face is
    /// up to the link's peer: the link is brought up as its own face.
    fn join_held_face(&mut self, state: &mut EngineState<L, C, Abi>, at: usize) -> bool {
        use wz_session_core::extmultilink::{CLOSE_REASON_INVALID, CLOSE_REASON_MAX_LINKS};

        let Some(max_links) = state
            .engine
            .transport
            .peer_links
            .as_ref()
            .map(|links| links.max_links().get())
        else {
            return false;
        };
        // The row the link joined as, with the names of its ends, told to the face's watchers.
        #[cfg(feature = "connectivity")]
        let mut told = None;
        let joined = {
            let Some(records) = records_of(self.slot) else {
                return false;
            };
            let actions = &*records.actions;
            let Some(peer) = actions.peer_session_zid() else {
                return false;
            };
            let Some(held) = state.faces.placed().find_map(|(other, place)| {
                let up = FaceRec::facts(place).and_then(|facts| facts.peer);
                (other != at && up == Some(peer)).then(|| HeldFace::new(other, place.id))
            }) else {
                return false;
            };
            let Some(face_row) = self.engine.direct.get(held.at()) else {
                return false;
            };
            // SAFETY: the face is up, so its row holds the link its placing made, whose parts go
            // only after the face's record let go of its wire under the session's lock
            // (`DirectFace::drop_recorded_link`), held here, the record found holding it.
            let face_actions = unsafe { face_row.placed_actions() };
            // The configuration compared is the one the session core compares, the peer's key
            // on each link, as the tokio engine's join compares it. A face whose link ran
            // without the extension holds no second link, as upstream's transport counts it
            // (`io/zenoh-transport/src/unicast/universal/transport.rs` @
            // `if let TransportLinkUnicastDirection::Inbound = link.inner_config().direction {`),
            // and the core adds a link only with the witness of the key, so a dialled one is
            // refused too.
            let verdict = match (face_actions.multilink_pubkey(), actions.multilink_pubkey()) {
                (None, None) => Err(CLOSE_REASON_MAX_LINKS),
                (Some(_), Some(key)) => match face_actions.authorize_link(&key) {
                    None => Err(CLOSE_REASON_INVALID),
                    // Only links taken off a port are counted against `max_links`.
                    Some(_)
                        if actions.link_accepted()
                            && self.taken_links(face_row, face_actions) >= max_links =>
                    {
                        Err(CLOSE_REASON_MAX_LINKS)
                    }
                    Some(bound) => Ok(bound),
                },
                _ => Err(CLOSE_REASON_INVALID),
            };
            match verdict {
                Err(reason) => {
                    actions.send_link_close(reason);
                    LinkEnd::abort(&self.face.end_handle());
                    None
                }
                Ok(bound) => {
                    // Read off the link's own kernel, before it goes.
                    self.face
                        .words
                        .joined_taken
                        .store(actions.link_accepted(), Ordering::Release);
                    face_actions.register_first_link(face_actions.link);
                    // The link's actions hold the face's kernel from here, and the kernel its
                    // handshake ran on goes.
                    face_row.words.kernel_holds.fetch_add(1, Ordering::AcqRel);
                    #[cfg(wz_push_runs)]
                    face_row.words.joins.fetch_add(1, Ordering::AcqRel);
                    #[cfg(wz_push_runs)]
                    self.engine.cut_runs();
                    face_row.words.joined_links.fetch_add(1, Ordering::AcqRel);
                    // SAFETY: the row's room holds the link's actions, reached under the
                    // session's lock and the row's read slot, both held, and by no send, the link
                    // being up at no face; the face's kernel stays while this link holds it.
                    unsafe {
                        wz_runtime_coop::transport::bind_kernel::<FaceRec<C, L, Abi>>(
                            self.face.session.place(),
                            face_row.session.place(),
                        );
                    }
                    self.face
                        .words
                        .kernel_of
                        .store(core::ptr::from_ref(face_row).cast_mut(), Ordering::Release);
                    // SAFETY: the link held its row's kernel from its placing, and its actions
                    // hold the face's now.
                    unsafe { self.face.release_kernel() };
                    face_actions.add_link(actions.link, bound);
                    // The link joined last, so the face's actions walk it last.
                    #[cfg(feature = "connectivity")]
                    {
                        let mut names = EndNames::default();
                        let links = match FaceLinkRow::at_of_actions(
                            face_actions,
                            usize::MAX,
                            &mut names,
                        ) {
                            Some(Err(links)) => links,
                            _ => 0,
                        };
                        let row = links
                            .checked_sub(1)
                            .and_then(|last| {
                                FaceLinkRow::at_of_actions(face_actions, last, &mut names)
                            })
                            .and_then(Result::ok);
                        told = row.map(|row| (row, names));
                    }
                    Some(held)
                }
            }
        };
        #[cfg(feature = "connectivity")]
        if let Some((row, names)) = told {
            state.link_joined(at, row, names);
        }
        // What the link carries lands in the face's tables.
        if let (Some(held), RowRecords::Link(records)) = (joined, self.slot.beside_mut()) {
            records.face = held;
            // A link the session's gossip dialled gives its node's next locator the turn.
            #[cfg(feature = "gossip")]
            if let Some(id) = state.faces.get(at).map(|place| place.id) {
                state.engine.gossip_dial_ended(id);
            }
        }
        true
    }

    /// Where the face's own link is lost while links of other rows joined the face: its link
    /// leaves the kernel's links before its cell goes, and the joined links are closed, the face
    /// going with the link it came up on. Each joined link's departure is held untold here, before
    /// the face's: upstream's transport tells each link it removes, and only after the last that
    /// the transport closed (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `callback.del_link(link);`).
    fn end_joined_links(&mut self, state: &mut EngineState<L, C, Abi>) {
        if self.face.words.joined_links.load(Ordering::Acquire) == 0 {
            return;
        }
        #[cfg(feature = "connectivity")]
        let cause = end_cause_of(self.slot);
        #[cfg(not(feature = "connectivity"))]
        let _ = state;
        #[cfg(wz_joins_apart)]
        debug_assert!(
            self.placing.is_some(),
            "a face's own link leaves the links that joined it with the face's place free"
        );
        if let Some(records) = records_of(self.slot) {
            records.actions.del_link(&records.actions.link);
        }
        let face = self.face;
        let engine = self.engine;
        for row in engine
            .direct
            .walked()
            .filter(|row| !core::ptr::eq(*row, face) && core::ptr::eq(row.kernel_row(), face))
        {
            // The link's loss, after, finds its departure told and tells nothing.
            #[cfg(feature = "connectivity")]
            state.joined_link_lost(row.at(), face.at(), false, cause);
            LinkEnd::abort(&row.end_handle());
        }
    }

    /// How many links of the face whose row is `face_row` and whose actions are `face_actions`
    /// were taken off a port: its own and those of the rows that joined it. Each joined row says
    /// it apart, as what the establishment of its link noted lies in the kernel it let go of.
    fn taken_links(
        &self,
        face_row: &DirectFace<L, C, Abi>,
        face_actions: &LinkActions<C, SinkOf<L>>,
    ) -> usize {
        let joined = self
            .engine
            .direct
            .walked()
            .filter(|row| {
                !core::ptr::eq(*row, face_row)
                    && core::ptr::eq(row.kernel_row(), face_row)
                    && row.words.joined_taken.load(Ordering::Acquire)
            })
            .count();
        // A face that goes on over joined links holds no link of its own.
        let own = face_actions.link_accepted() && !face_row.words.carried.load(Ordering::Acquire);
        joined.saturating_add(usize::from(own))
    }
}

#[cfg(all(test, wz_push_runs, wz_face_joins))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Count a link joined to every face, as one that joined and went at once leaves it counted.
    pub(crate) fn count_a_join(&self) {
        for row in self.direct.walked() {
            row.words.joins.fetch_add(1, Ordering::AcqRel);
        }
        self.cut_runs();
    }
}

#[cfg(all(wz_face_joins, any(feature = "gossip", feature = "scout-autoconnect")))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Whether the face at `at` of `core` takes no link dialled at `locator`: its peer ran no
    /// multilink extension, so a second link would be refused, or a link of the face carries the
    /// same priorities with the same reliability already.
    pub(super) fn face_takes_no_link(
        &self,
        core: &EngineState<L, C, Abi>,
        at: usize,
        locator: &str,
    ) -> bool {
        let up = core.faces.get(at).is_some_and(|place| {
            matches!(place.life.phase(), LinkPhase::Up) && FaceRec::facts(place).is_some()
        });
        let Some(row) = self.direct.get(at).filter(|_| up) else {
            return true;
        };
        // SAFETY: the face stands, its link up, read under the session's lock the caller holds: the
        // row's parts, the actions among them, go only after the face's record let go of its wire
        // under that lock (`DirectRowOwn::drop_recorded_link`).
        let actions = unsafe { row.placed_actions() };
        !actions.multilink_negotiated() || actions.holds_link_as(locator)
    }
}

/// How many rows hold a link that joined the face of another row: what a test of the join reads,
/// compiled where those tests are (`tests::multilink_join`).
#[cfg(all(test, feature = "std", feature = "connectivity", wz_face_joins))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    pub(crate) fn joined_links(&self) -> usize {
        self.direct.walked().filter(|row| row.joined()).count()
    }

    /// How many joined links the faces count standing: each counted down at its link's loss,
    /// which may come before the row lets the link go (`Self::joined_links`).
    #[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
    pub(crate) fn links_standing_joined(&self) -> usize {
        self.direct
            .walked()
            .map(|row| row.words.joined_links.load(Ordering::Acquire))
            .sum()
    }

    /// How many rows of the table, walked or not, still hold a link that joined another row's
    /// face: a row whose face went is walked no more (`Self::joined_links`) while it may still
    /// hold the link, until its read lets the link go.
    #[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
    pub(crate) fn rows_holding_joined_links(&self) -> usize {
        self.direct.iter().filter(|row| row.joined()).count()
    }

    /// How many rows owe the parts of a joined link they lost to the place of the face it joined
    /// (`Left::JoinedOwed`), and whether the session is marked so (`Session::owes_parts`).
    #[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
    pub(crate) fn rows_owing_joined_parts(&self) -> (usize, bool) {
        (
            self.direct
                .iter()
                .filter(|row| row.words.left.get() == Left::JoinedOwed)
                .count(),
            self.owes_parts.load(Ordering::Acquire),
        )
    }

    /// The place of the first face a link of another row joined.
    #[cfg(all(wz_joins_apart, wz_face_places, debug_assertions))]
    pub(crate) fn joined_face_at(&self) -> Option<usize> {
        self.direct
            .walked()
            .find(|row| row.words.joined_links.load(Ordering::Acquire) != 0)
            .map(|row| row.at())
    }

    /// How many faces go on over joined links, their own lost.
    pub(crate) fn carried_faces(&self) -> usize {
        self.direct
            .walked()
            .filter(|row| row.words.carried.load(Ordering::Acquire))
            .count()
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The faces a read turns, in the order of the face table's rows (`PumpRows::faces`): the
    /// dial role's, whose life dials the session's endpoints whether or not it holds a link, then
    /// each past it whose row holds a face; where no row lies past the dial role's, that one.
    #[cfg(any(feature = "router", all(test, feature = "std")))]
    #[inline(always)]
    pub(super) fn turned(&self) -> impl Iterator<Item = &DirectFace<L, C, Abi>> {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.direct.faces()
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            self.direct.walked()
        }
    }

    /// The number of the next take of a publish that reads which faces are up
    /// (`DirectFace::reached_by`): drawn under the session's lock, so the takes are numbered in the
    /// order they hold it and against the links placed under it, from one. A word of 64 bits is not
    /// spent by any count of puts; were it, the number would stay at its last rather than wrap
    /// below the links placed before it.
    #[cfg(all(wz_fans_out, any(wz_face_places, wz_send_lock)))]
    pub(super) fn next_put(&self) -> u64 {
        self.put_takes
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1)
    }

    /// The number the next take of a publish draws (`Self::next_put`), read under the session's
    /// lock: the first take that can find up a link placed now (`DirectFace::up_from_take`).
    #[cfg(any(wz_face_places, wz_send_lock))]
    fn first_take_after(&self) -> u64 {
        self.put_takes.load(Ordering::Relaxed).saturating_add(1)
    }

    /// Make the read slot of every row of the face table that holds none, as each row's first face
    /// would: for a test that reads every row's slot with no face taken.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "reassembly-router",
        wz_face_spans
    ))]
    pub(crate) fn make_every_face(&self) {
        let core = self.lock();
        for at in 0..self.direct.len() {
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
        // It stands up in one place, whatever the open came to, so the open carries one stand-up;
        // where reads lead and follow each other, it stands up before it reads.
        #[cfg_attr(wz_leaders, allow(unused_mut))]
        let mut seat = self.seat.sit_when_free(self);
        let mut ended = false;
        let partial = match self.begin_links()? {
            OpenWaits::Ended { partial } => {
                ended = true;
                Some(partial)
            }
            _ if until == OpenUntil::DialBegun => return Ok(()),
            OpenWaits::Nothing => return Ok(()),
            #[cfg(feature = "group")]
            OpenWaits::Groups => None,
            OpenWaits::Dial { partial } => Some(partial),
        };
        #[cfg(wz_leaders)]
        drop(seat);
        self.read_until_open(
            #[cfg(not(wz_leaders))]
            &mut seat,
            ended,
            partial.unwrap_or(false),
        )?;
        #[cfg(feature = "listen")]
        if partial.is_some() {
            self.open_besides(
                #[cfg(not(wz_leaders))]
                &mut seat,
            )?;
        }
        Ok(())
    }

    /// The first turn of the session's links, made in the reader's seat its caller holds: the
    /// ports bound, the groups joined and the first endpoint's dial begun. Every opening is this
    /// one, the open's own (`Self::open_links`) and that of the first step of a session whose open
    /// returned before its links (`Self::open_first`). What the reads after it wait for, or why the
    /// session ended at it.
    fn begin_links(&self) -> Result<OpenWaits, OpenError> {
        // A node's router is made before its first face comes up, so that no face is told
        // anything by the session itself.
        #[cfg(feature = "router")]
        if self
            .live()
            .is_some_and(|held| held.0.engine.config.node.is_some())
        {
            self.routes_from_here();
        }
        // A session that is no node opens the spans of what its links declare from its first link.
        #[cfg(feature = "tracing-spans")]
        self.open_routing_spans();
        #[cfg(all(wz_owners, feature = "quic"))]
        if let Some(held) = self.live() {
            if let Some(owner) = held.0.engine.port_wake.as_ref() {
                owner.wake_owners_with(Some(self.owners_waker()));
            }
        }
        // The dial role's place knows its reader before its first parts come, as a row made
        // after the open does (`Self::make_row`): no program's call reaches it before the open. A
        // session that dials nothing has no such place, its first left to the first face that
        // comes: a walk ends short of it, and its page stays untouched.
        let mut held = self.direct.slots().next().flatten().map(|face| {
            #[cfg(wz_place_waits)]
            face.site.know_reader(self.link_reader(0));
            (face, face.hold_slot())
        });
        {
            let mut core = self.lock_called();
            let core = &mut core.0;
            #[cfg(feature = "key-set-closed")]
            core.install_key_gates();
            #[cfg(wz_interest_future)]
            core.keep_peer_interests();
            // When the program's declarations go on the wire, and whether they leave it before the
            // close, is the session's, stated before anything is declared.
            tables_mut(&mut core.app).rule(&core.engine.policy);
            core.open_ports()?;
            #[cfg(not(feature = "group"))]
            core.join_groups()?;
        }
        #[cfg(feature = "router")]
        self.ports_bound();
        #[cfg(feature = "group")]
        self.settle_groups()?;
        let (partial, waits) = {
            let mut core = self.lock_called();
            let core = &mut core.0;
            if held.is_none() || core.starts_alone() {
                // A dial role that dials nothing has no link to look at and no time of its own:
                // its face rests from the open on, which is all the open waits for of it.
                #[cfg(any(feature = "listen", feature = "group"))]
                if let Some((face, _)) = &held {
                    self.direct.set_rests(face, true);
                }
                // Nor is any link of such a session its first transport.
                #[cfg(feature = "listen")]
                core.engine.config.initial_final.past_a_listener(true);
                self.dial_opened.store(true, Ordering::Release);
                // What the open moved (each group's face placed and first stepped) is settled
                // here, as the open's end settles it once a dialled link came up: a count the open
                // left moved would bound the first read's wait at nothing (`Self::seat_wait`).
                core.settle_ledger();
                #[cfg(not(feature = "group"))]
                return Ok(OpenWaits::Nothing);
                #[cfg(feature = "group")]
                return Ok(OpenWaits::Groups);
            } else {
                // An open that no endpoint answers ends once its retry is over, unless its face
                // rests (`LinkPlan::rest_or_require`).
                let partial = core.rest_or_require();
                // Whether it waits for a link at all is its endpoints' to state.
                #[cfg(feature = "link-times")]
                let waits = core.settle_first_open();
                #[cfg(not(feature = "link-times"))]
                let waits = true;
                (partial, waits)
            }
        };
        // The open's look is a read's look at the dial role's face, whose life, not opened yet,
        // reads the open as its input (`Self::look_input`): the session it ends is ended as a
        // read's look ends it, a placing it owes is made by the read's next look, and the open is
        // over where it settled the face (`Self::look`).
        let ended = !held.as_mut().is_some_and(|(face, slot)| {
            self.look(
                face,
                &mut slot.0,
                #[cfg(any(feature = "listen", feature = "group"))]
                &mut RowWalk::new(
                    #[cfg(feature = "group")]
                    None,
                ),
            )
            .is_ok()
        });
        Ok(if ended {
            OpenWaits::Ended { partial }
        } else if waits {
            OpenWaits::Dial { partial }
        } else {
            OpenWaits::Nothing
        })
    }

    /// Open the links of a session whose open returned before them, at the first step made of it
    /// (`link-activation` `at-first-run`): `Self::open_first`, nothing for any other step. Asked by
    /// each reader once it sat, before it reads.
    #[inline(always)]
    pub(super) fn open_at_step(&self) {
        if held::RETURNS && self.links_held.load(Ordering::Relaxed) == held::FIRST_STEP {
            self.open_first();
        }
    }

    /// The first turn of the links of a session whose open returned before them
    /// (`Self::begin_links`), its reader in the seat: nothing of it waits for a dial's answer, so
    /// the steps from this one on complete the opening as they complete a dial begun again. One
    /// refused ends the session, as a failed open drops it, and why is kept for the program
    /// (`Self::opening_failed`). A session whose close began opens nothing.
    #[cold]
    #[inline(never)]
    fn open_first(&self) {
        if self.is_closing() || self.closed.load(Ordering::Acquire) {
            return;
        }
        self.links_held.store(held::OPENING, Ordering::Release);
        match self.begin_links() {
            // The look kept why, read as the open's own answer (`Self::look`).
            Ok(OpenWaits::Ended { .. }) => {}
            Ok(waits) => {
                #[cfg(feature = "scout-answer")]
                self.begin_answering();
                // Endpoints that have no open wait for them leave the session open here.
                if matches!(waits, OpenWaits::Nothing) {
                    self.links_held.store(held::NONE, Ordering::Release);
                } else {
                    let _ = self.settle_opening();
                }
            }
            Err(refused) => self.end_opening(refused),
        }
    }

    /// End the session at its opening, `why` kept for the program (`Self::opening_failed`).
    #[cold]
    fn end_opening(&self, why: OpenError) {
        self.lock_called().0.engine.ended_by = Some(why);
        self.end_with_links();
    }

    /// Read whether the opening the session's steps make (`Self::open_first`) is over: once the
    /// dial role's face came to what an open waits for and each endpoint dialled besides it
    /// answered or was given up, the session is open, or, told to fail on one of those it did not
    /// reach, ended with an open's partial connectivity. `Err` where it ended the session here.
    fn settle_opening(&self) -> Result<(), SessionClosed> {
        if !held::RETURNS
            || self.links_held.load(Ordering::Acquire) != held::OPENING
            || !self.dial_opened.load(Ordering::Acquire)
        {
            return Ok(());
        }
        #[cfg(feature = "listen")]
        {
            let (pending, short) = self.live().map_or((true, false), |live| {
                (live.0.besides_pending(), live.0.besides_short())
            });
            if pending {
                return Ok(());
            }
            if short {
                self.end_opening(OpenError::PartialConnectivity);
                return Err(SessionClosed);
            }
        }
        self.links_held.store(held::NONE, Ordering::Release);
        Ok(())
    }

    /// The groups of the open: the face of each made (`Self::make_groups`), then its row's first
    /// turn (`Self::group_turn`), whose look joins the group and whose step sends its first JOIN
    /// with the session let go of as a read steps it, made while the open holds the dial role's
    /// slot, so no read of the rows can make it. A node's router, made before the links are
    /// opened, holds the groups as faces before a step reads what a member sends
    /// (`Self::route_groups`). Why the session ended for the first group whose life ends it.
    // Out of line: the joins' and the steps' values are the open's alone, never in the frame its
    // reads lie under (`Self::open_links`).
    #[cfg(feature = "group")]
    #[inline(never)]
    fn settle_groups(&self) -> Result<(), OpenError> {
        if !self.joins_groups {
            return Ok(());
        }
        self.make_groups()?;
        #[cfg(feature = "router")]
        self.route_groups();
        // No wait was made: no group waits in its receive.
        let mut walk = RowWalk::new(None);
        // A program may answer a join while the open asks it for another group's: each such answer
        // is judged before the open returns, by one more turn of its row.
        for again in [false, true] {
            if again && !cfg!(feature = "app-transport") {
                break;
            }
            for (_, row) in self.direct.group_rows() {
                let mut held = row.hold_slot();
                if again && !held.0.rx().group().is_some_and(|pump| pump.brings()) {
                    continue;
                }
                // The row holds no session to step before its look, which reads the clock.
                if self.group_turn(row, &mut held.0, &mut walk, 0).is_err() {
                    let why = self.lock_called().0.engine.ended_by.take();
                    return Err(why.unwrap_or(OpenError::NoEndpoint));
                }
            }
        }
        Ok(())
    }

    /// Read until what the open waits for came: the dial role's face came to what it waits for
    /// (`Self::look`'s `opened`), and each group's first JOIN left, as zenoh-pico's open of a
    /// group writes its JOIN before it returns
    /// (`vendor/zenoh-pico/src/transport/multicast/transport.c` @
    /// `ret = _z_link_send_t_msg(zl, &jsm, NULL);`); or with why the session `ended`, by a
    /// look that kept why: the open's own or a read's. The handshake is read by a program's reads
    /// (`Self::open_read`), so a port the open bound takes a connection meanwhile, as upstream
    /// zenoh's runtime accepts on its listeners while its open dials. `partial`: whether an end of
    /// the dial role's walk is the open's partial connectivity (`dial_refusal`).
    #[cfg_attr(not(feature = "group"), inline(always))]
    fn read_until_open(
        &self,
        #[cfg(not(wz_leaders))] own: &mut ReaderOwn,
        mut ended: bool,
        partial: bool,
    ) -> Result<(), OpenError> {
        while !ended && (!self.dial_opened.load(Ordering::Acquire) || self.groups_open()) {
            ended = self
                .open_read(
                    #[cfg(not(wz_leaders))]
                    own,
                    NO_STEP_BOUND_US,
                )
                .is_err();
        }
        if ended {
            let why = self.lock_called().0.engine.ended_by.take();
            return Err(dial_refusal(why.unwrap_or(OpenError::NoEndpoint), partial));
        }
        Ok(())
    }

    /// Whether the open still waits for a group (`Groups::groups_open`): none in a session that
    /// joins none, nor in a build that does not.
    #[inline(always)]
    fn groups_open(&self) -> bool {
        #[cfg(feature = "group")]
        {
            self.joins_groups && self.live().is_some_and(|held| held.0.groups_open())
        }
        #[cfg(not(feature = "group"))]
        {
            false
        }
    }

    /// One read of the open's, made as a program's read is: from the reader's seat the open holds
    /// (`own`), or, where reads may lead and follow each other, sitting in it anew
    /// (`Self::read_direct`). It waits at most `most_us`, and the faces' dues bound its wait where
    /// that is no bound of its own (`NO_STEP_BOUND_US`).
    fn open_read(
        &self,
        #[cfg(not(wz_leaders))] own: &mut ReaderOwn,
        most_us: u64,
    ) -> Result<(), SessionClosed> {
        #[cfg(not(wz_leaders))]
        {
            self.pump(
                own,
                #[cfg(any(feature = "listen", feature = "group"))]
                None,
                most_us,
                &mut StepRead::default(),
            )
            .map(|_| ())
        }
        #[cfg(wz_leaders)]
        {
            took_nothing(self.read_direct(most_us, &mut StepRead::default())).map(|_| ())
        }
    }

    /// Read until each endpoint the dial role's face left (`DialSet::Every`), dialled as a face of
    /// its own by the look that found that face up or held (`Self::look`), answered or was given
    /// up, as zenoh-pico's peer open adds each peer before it returns: a face that is not reached
    /// is passed over, and the open goes on. The open reads them as it read its handshake
    /// (`Self::open_read`). The faces it dials meanwhile to the nodes its gossip names are waited
    /// for no longer than the gossip's window from here (`AddedFaces::told_until_us`), each read
    /// then bounded by what is left of it, and the open returns past it with them still under way.
    #[cfg(feature = "listen")]
    fn open_besides(&self, #[cfg(not(wz_leaders))] own: &mut ReaderOwn) -> Result<(), OpenError> {
        #[cfg(feature = "gossip")]
        let told_until_us = self.live().map_or(0, |live| {
            let since_us = live.0.engine.clock.now_us();
            live.0.told_until_us(since_us)
        });
        loop {
            // How long the next read may wait, the session's hold let go of before it reads.
            let waits = self.live().and_then(|live| {
                if live.0.besides_pending() {
                    return Some(NO_STEP_BOUND_US);
                }
                #[cfg(feature = "gossip")]
                {
                    let left_us = told_until_us.saturating_sub(live.0.engine.clock.now_us());
                    if left_us > 0 && live.0.told_pending() {
                        return Some(left_us);
                    }
                }
                None
            });
            let Some(most_us) = waits else {
                break;
            };
            self.open_read(
                #[cfg(not(wz_leaders))]
                own,
                most_us,
            )
            .map_err(|SessionClosed| OpenError::NoEndpoint)?;
        }
        if self.live().is_some_and(|live| live.0.besides_short()) {
            return Err(OpenError::PartialConnectivity);
        }
        Ok(())
    }

    /// A read the program makes, its step (`Session::step_at`), its `zp_spin_once`
    /// (`Session::read`) and its `zp_read` (`Session::read_took`): it waits at most `most_us`
    /// microseconds, and no longer than the config has a read wait (`Self::program_wait_us`). One
    /// that waits for nothing ends here where nothing is there for it (`Self::stands_quiet`), with
    /// no seat taken and no row walked, as most reads of a program that polls do; any other is
    /// [`Self::read_direct`].
    #[inline(always)]
    pub(super) fn read_for_program(
        &self,
        most_us: u64,
        at: &mut StepRead,
    ) -> Result<Took, StepRefused> {
        #[cfg(any(feature = "listen", feature = "group"))]
        let most_us = self.program_wait_us(most_us);
        #[cfg(any(feature = "listen", feature = "group"))]
        if most_us == 0 && self.stands_quiet(at) {
            return Ok(Took::NONE);
        }
        self.read_direct(most_us, at)
    }

    /// How long a read of the program's asked to wait at most `most_us` waits: no longer than the
    /// config's bound of a read's wait, which every wait gathered is held to as well
    /// (`Timing::own_waits`), so a session told to wait for nothing is read as one whose step is.
    ///
    /// A session that joined a group keeps the bound it is given: its read of no flow is told by the
    /// walk of the group's row (`super::ReadTook::NoDatagram`), which a read bounded at nothing
    /// may leave out.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn program_wait_us(&self, most_us: u64) -> u64 {
        // The wait of a program's own step of no bound: the config leaves nothing less.
        if most_us == 0 {
            return 0;
        }
        #[cfg(feature = "group")]
        if self.joins_groups {
            return most_us;
        }
        most_us.min(self.due.idle_wait_us())
    }

    /// The read of a session whose read steps its faces itself: one wait for the input of any
    /// face or the earliest deadline, for at most `most_us` microseconds, then each face turned in
    /// the order of the face table's rows (`Self::pump`), every record handed out as it is read.
    /// The read sits in the reader's seat for its pass (`seat::ReaderSeat`); one that finds the seat
    /// taken reads nothing and returns at once (`Self::sit_to_read`), the reader in the seat
    /// reading the links meanwhile, except where reads lead and follow each other and the
    /// session's `concurrent-reads` policy is on, where it waits for the seat as a follower. A read
    /// from a callback reads nothing either: any delivery marks its thread as delivering.
    ///
    /// The clock is read once where the read does not wait, and once more after a wait: `at`
    /// is left at the last reading, for what the read's caller counts from it (`Self::report_read`),
    /// and as it was where the read found the seat taken. A build whose session takes the dial role's
    /// face alone keeps no due beside the lock (`SessionDue`): it reads the clock under its holds
    /// and leaves `at` as it was.
    ///
    /// Once it sat, the seat goes whole to the body that reads, by the last call made here
    /// (`Self::turn_marked`, `Self::read_unmarked`): nothing of this frame stands under the read
    /// and the callbacks it runs.
    pub(crate) fn read_direct(&self, most_us: u64, at: &mut StepRead) -> Result<Took, StepRefused> {
        // Taken before the read may be refused, whose report then counts from what stands.
        #[cfg(any(feature = "listen", feature = "group"))]
        let marked = at.left_us.take().is_some();
        // A callback reads nothing either while a delivery other than a read's runs it (a put to
        // the session's own subscribers): a record read here would be handed to a callback inside
        // another.
        if !self.deliveries.delivers_here() {
            // Where reads lead and follow each other, the read leads a pass in the seat and steps
            // what it claimed after it stood up. The read of a session with one reader sits for
            // all of it, and one beside the read task, or beside another read of the program's,
            // finds the seat taken.
            #[cfg(wz_leaders)]
            if !self.sole_reader {
                let read = self.lead_read(most_us, None, at).map(|()| Took::NONE);
                self.hand_over_close();
                return read;
            }
            if let Some(seat) = self.sit_to_read(most_us) {
                #[cfg(any(feature = "listen", feature = "group"))]
                if marked {
                    return self.turn_marked(seat, most_us, at);
                }
                return self.read_unmarked(seat, most_us, at);
            }
        }
        let refused = self.reads_nothing();
        #[cfg(feature = "threads")]
        self.hand_over_close();
        Err(refused)
    }

    /// The read of a program that was told no marks its rows are turned by, sitting in `seat`: one
    /// pass of the rows (`Self::pump`), and the reader's stand-up.
    // Out of line where a step's door may tell marks: the turn by them ends here too, with its own
    // frame let go of.
    #[cfg_attr(any(feature = "listen", feature = "group"), inline(never))]
    #[cfg_attr(not(any(feature = "listen", feature = "group")), inline(always))]
    fn read_unmarked(
        &self,
        mut seat: super::seat::Seated<'_, ReaderOwn, Self>,
        most_us: u64,
        at: &mut StepRead,
    ) -> Result<Took, StepRefused> {
        self.open_at_step();
        let read = self.pump(
            &mut seat,
            #[cfg(any(feature = "listen", feature = "group"))]
            None,
            most_us,
            at,
        );
        #[cfg(any(feature = "listen", feature = "group"))]
        if self.asks_after(&seat, most_us, &read, at) {
            let mut ready = ReadyRows::none(0);
            self.step_asks(&mut seat, NONE_LENT, &mut ready, at);
        }
        self.stand_up(seat, read)
    }

    /// Whether a step that made `read` asks its links once more (`Self::step_asks`), for its
    /// report and for the steps after it: one bounded at nothing (`most_us`) that turned a row and
    /// left nothing of it in `at`.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn asks_after(
        &self,
        own: &ReaderOwn,
        most_us: u64,
        read: &Result<Took, SessionClosed>,
        at: &StepRead,
    ) -> bool {
        most_us == 0
            && tells_what_is_held(self.rooms.waits())
            && read.is_ok()
            && at.left_us.is_none()
            && own.asks_links()
    }

    /// The end of a read a program made in `seat`: its reader stands up, then lets go of the links
    /// of a session closed meanwhile (`Self::hand_over_close`). `read`, as the program is told it.
    // Out of line where a stand-up tells who waits for the seat: each body that reads ends here.
    #[cfg_attr(feature = "threads", inline(never))]
    #[cfg_attr(not(feature = "threads"), inline(always))]
    fn stand_up(
        &self,
        seat: super::seat::Seated<'_, ReaderOwn, Self>,
        read: Result<Took, SessionClosed>,
    ) -> Result<Took, StepRefused> {
        self.stands_up(seat, read)
    }

    /// [`Self::stand_up`] in the frame of the turn a received message is read by, whose end every
    /// such read passes.
    #[inline(always)]
    fn stands_up(
        &self,
        seat: super::seat::Seated<'_, ReaderOwn, Self>,
        read: Result<Took, SessionClosed>,
    ) -> Result<Took, StepRefused> {
        drop(seat);
        #[cfg(feature = "threads")]
        self.hand_over_close();
        read.map_err(StepRefused::from)
    }

    /// The turn of the rows whose links the step's door found marked, all else it read standing
    /// (`Self::stands_quiet`), its reader sitting in `seat`: each is owed its step and has nothing
    /// due, and no other row is reached. With nothing moved, the read looks for itself
    /// (`Self::read_unmarked`) where another read sat since the door, the marks are of entries this
    /// reader's last wait did not name, or one is a port's or a dial's.
    ///
    /// It leaves the next steps what the door read, with the due of each row it turned where that is
    /// sooner: a due the turn put later stands in what is left as it was, never later than the
    /// truth, and the step made then looks at all. Nothing is left where a row it turned was looked
    /// at, names another entry, or is owed something, nor where the session's own turn was made or
    /// input was sorted to another row.
    // Out of line: a read that was told no marks, of a program that waits or of the read task,
    // carries neither its frame nor its code.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(never)]
    fn turn_marked(
        &self,
        mut seat: super::seat::Seated<'_, ReaderOwn, Self>,
        most_us: u64,
        at: &mut StepRead,
    ) -> Result<Took, StepRefused> {
        use wz_runtime_coop::session_drive::LinkWaits;
        // Read anew in the seat, where no other read moves it: one that sat since the door let the
        // look go, or left a later one whose marks are these.
        // The arms said cold here and in the row's step and walk lie behind their bodies
        // (`StreamFlow::receive` says why).
        let kept = if seat.waits.any(SessionWaits::MARKED) {
            self.quiet.kept()
        } else {
            cold_path();
            None
        };
        let (kept_us, marks) = kept.unwrap_or((u64::MAX, 0));
        let waits = self.rooms.waits();
        let bits = waits.marks() & marks;
        // Anything but a face's input is a port's or a dial's, told by a gathered wait alone.
        if bits == 0 || bits & seat.others != 0 {
            cold_path();
            return self.read_unmarked(seat, most_us, at);
        }
        let own: &mut ReaderOwn = &mut seat;
        #[cfg(all(test, feature = "threads"))]
        let inside = ReaderInside::enter(&self.takes);
        #[cfg(test)]
        self.takes.marked_turns.fetch_add(1, Ordering::Relaxed);
        // What the last look left is this read's to move.
        self.quiet.clear();
        // The last wait's marks: this pass was given none.
        #[cfg(feature = "listen")]
        {
            own.ports = PortsFound::NONE;
        }
        #[cfg(feature = "scout-answer")]
        own.waits.set(SessionWaits::SCOUTS, false);
        own.waits.set(SessionWaits::DIALS_NAMED, false);
        let Some(mut reading) = self.pass_reading(false, at.now_us) else {
            cold_path();
            #[cfg(all(test, feature = "threads"))]
            drop(inside);
            return self.stand_up(seat, Err(SessionClosed));
        };
        reading.marked = true;
        // The rows are turned off the entries that name them, so none is named beside.
        let mut ready = ReadyRows::none(0);
        let pass = reading.with(&ready);
        let mut walk = RowWalk::new(
            #[cfg(feature = "group")]
            None,
        );
        // An instant that came, 0, once a row leaves something owed: nothing is then left for the
        // next steps (`Self::step_found`).
        let mut due_us = kept_us;
        let mut read = Ok(());
        // The faces' entries lie in the order of their rows (`Self::face_entries`), one a row.
        for entry in own.room.iter() {
            let Some(face) = entry.face_row().and_then(|at| self.direct.get(at)) else {
                continue;
            };
            if waits.mark_of(entry.on).is_none_or(|bit| bits & bit == 0) {
                continue;
            }
            #[cfg(test)]
            self.takes.face_passes.fetch_add(1, Ordering::Relaxed);
            read = self.row_turn(face, &mut self.seat_slot(face).0, &mut walk, &pass);
            if read.is_err() {
                cold_path();
                break;
            }
            due_us = due_us.min(self.rests_until(face));
        }
        if walk.looked_us.is_some() {
            cold_path();
            due_us = 0;
        }
        self.settle_pass();
        let session_us = self.session_due_us();
        let came = session_us <= pass.now_us;
        #[cfg(feature = "listen")]
        let came = came || own.waits.any(SessionWaits::ASKS_PORTS);
        #[cfg(all(feature = "threads", feature = "udp-listen"))]
        let came = came || self.sort_told.told();
        if read.is_ok() && came {
            cold_path();
            due_us = 0;
            read = self
                .end_pass(
                    own,
                    walk.looked_us,
                    &pass,
                    #[cfg(wz_leaders)]
                    None,
                )
                .map(|_| ());
        } else {
            #[cfg(test)]
            self.takes.passes_ended.fetch_add(1, Ordering::Release);
        }
        let read = self.read_ends(None, read.map(|()| walk.took));
        // What a turn left in its link, or came meanwhile, is due at once.
        let kept = self.quiet.marks();
        if waits.marks() & kept == 0 && read.is_ok() {
            // What came or was moved since the door has the next step look, as its word was not
            // cleared.
            let _ = self.step_found(false, session_us, due_us, at, Some(kept));
        }
        if self.asks_after(own, most_us, &read, at) {
            self.step_asks(own, NONE_LENT, &mut ready, at);
        }
        // Counted out before the seat is free: the reader that sits next is inside alone.
        #[cfg(all(test, feature = "threads"))]
        drop(inside);
        self.stands_up(seat, read)
    }

    /// Whether nothing is there for a step bounded at nothing, known with no walk of what the rows
    /// hold and no seat taken: the last look found nothing and left what it read (`Self::quiet`), and
    /// since then no link of the session's was marked, no due of a row was moved, no send left a due or
    /// a write owed on a row, and nothing came due. `at` is then left the clock and how long from there
    /// nothing is due, as the look leaves them. Where links were marked and all the rest stands, `at`
    /// is left the same, and the read turns their rows (`Self::turn_marked`).
    ///
    /// It moves nothing and clears nothing, so what it does not read stands for the next step. A
    /// send writes its row's due word and what it owes with nothing of the session held, so those
    /// are read off each row; every other writer beside the seat holds the session's lock,
    /// which leaves the session's due (`SessionDue`), or says what it moved (`Self::stirred`). A
    /// read that sits meanwhile clears what was left before it moves anything, and it is read once
    /// more after all the rest (`QuietKept::stands`). A read from a callback is not told apart
    /// here: with nothing there it reads nothing as any other does, a read's own callback finds
    /// what was left cleared, and one with something there is refused past the door
    /// (`Self::read_direct`). Reads that lead and follow each other step rows with nobody in the
    /// seat.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    pub(crate) fn stands_quiet(&self, at: &mut StepRead) -> bool {
        use wz_runtime_coop::session_drive::LinkWaits;
        if !tells_what_is_held(self.rooms.waits()) {
            return false;
        }
        #[cfg(wz_leaders)]
        if !self.sole_reader {
            return false;
        }
        #[cfg(test)]
        if self.takes.hooks_a_wait() {
            return false;
        }
        if self.stirred.is_stirred()
            || self.closed.load(Ordering::Acquire)
            || self.quiet.kept().is_none()
        {
            return false;
        }
        // Before all it is held to, which is read by loads alone: nothing of the door is kept over
        // the call of the clock, in a register the program's call would save.
        let now_us = self.due.now_us();
        let Some((kept_us, marks)) = self.quiet.kept() else {
            return false;
        };
        let bits = self.rooms.waits().marks() & marks;
        let due_us = kept_us.min(self.session_due_us());
        let mut links_due = wz_session_core::due_word::LeastDue::NONE;
        for face in self.direct.walked() {
            if !face.words.read.marks.turned() {
                continue;
            }
            #[cfg(wz_runtime_link_owes)]
            if face.site.facts().owes_write() {
                return false;
            }
            // The session asks a link it lets go of to end from any thread.
            if face.words.owes.word().end_asked() {
                return false;
            }
            // Whether the link is established is not asked, as a wait asks it
            // (`DirectFace::word_due_us`): in its handshake the word holds that one's deadline or
            // is to be read anew, which is a step's to do, and a link let go of leaves none in it.
            links_due = links_due.and(&face.words.due_word.0);
        }
        let due_us = due_us.min(links_due.due_us(self.epoch_us));
        let left_us = core::num::NonZeroU64::new(due_us.saturating_sub(now_us));
        // Only another thread's read moves what was kept since it was read here.
        if left_us.is_none() || (cfg!(feature = "threads") && !self.quiet.stands(kept_us)) {
            return false;
        }
        at.now_us = now_us;
        at.left_us = left_us;
        #[cfg(test)]
        if bits == 0 {
            self.takes.short_steps.fetch_add(1, Ordering::Relaxed);
            self.takes.passes_ended.fetch_add(1, Ordering::Release);
        }
        bits == 0
    }

    /// The read the read task makes, over and over, as one of the reads that lead and follow each
    /// other (`ReaderBody`): [`Self::read_direct`], with no bound of its own
    /// ([`NO_STEP_BOUND_US`]), of the run of read tasks `run` the read's thread was made in.
    #[cfg(wz_leaders)]
    pub(super) fn lead_on_task(&self, run: usize) -> Result<(), SessionClosed> {
        took_nothing(
            self.lead_read(NO_STEP_BOUND_US, Some(run), &mut StepRead::default())
                .map(|()| Took::NONE),
        )
        .map(|_| ())
    }

    /// Whether the run of read tasks `run` names is over, `None` naming a read of no task. A stop
    /// moves the engine's run and wakes the session's wait once, which ends the wait of the read
    /// seated then; a read of the task that begins after it holds the run its thread was made in
    /// and reads this once it sat, so one whose run is over reads nothing, and its passes are of
    /// that run, never of the one the stop began.
    #[cfg(feature = "threads")]
    fn run_over(&self, run: Option<usize>) -> bool {
        run.is_some_and(|run| self.run_now() != run)
    }

    /// The read the read task makes, over and over, sitting in the reader's seat for its whole
    /// run (`ReaderBody`), `own` what the seat holds: [`Self::read_direct`], with no bound of its
    /// own ([`NO_STEP_BOUND_US`]), of the run of read tasks `run`; one whose run is over reads
    /// nothing (`Self::run_over`).
    #[cfg(feature = "threads")]
    pub(super) fn read_on_task(
        &self,
        own: &mut ReaderOwn,
        run: usize,
    ) -> Result<(), SessionClosed> {
        if self.run_over(Some(run)) {
            return took_nothing(Err(self.reads_nothing())).map(|_| ());
        }
        self.pump(
            own,
            #[cfg(any(feature = "listen", feature = "group"))]
            Some(run),
            NO_STEP_BOUND_US,
            &mut StepRead::default(),
        )
        .map(|_| ())
    }

    /// Why a read reads nothing: the session is closed, or another read of it is under way, the one
    /// this read was made inside among them.
    fn reads_nothing(&self) -> StepRefused {
        if self.closed.load(Ordering::Acquire) {
            StepRefused::Closed
        } else {
            StepRefused::ReadUnderWay
        }
    }

    /// A read that leads a pass of the rows (`leader_seat`): it sits in the reader's seat for at
    /// most `most_us` microseconds, a follower while another read leads, and one that does not sit
    /// reads nothing. Seated, it leads the pass (`Self::lead`): one wait over the faces no other
    /// read steps now, the faces the pass owes a turn claimed, the groups turned and the session's
    /// own entry served. It stands up, so the next read leads the next pass while this one turns
    /// the faces it claimed (`Self::step_lent`) and hands out what they read, then gives their rows
    /// back (`Self::give_back`) and makes the calls the pass's own entry left
    /// (`Self::make_seat_calls`). The read task's reads are those of the run `task` names, `None`
    /// for any other read's: one leads another pass where its run goes on, its wait did not run the
    /// read's whole bound with nothing found and the pass made no look, as the read task of a
    /// session with one reader passes again (`Self::pump`); one whose run is over reads nothing
    /// (`Self::run_over`); any other read returns once its pass is done, as zenoh-pico's `zp_read`
    /// does. It stands up before the calls a pass left: one of them may close the session, whose
    /// rows a close from outside a step lets go itself.
    #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
    #[inline(never)]
    fn lead_read(
        &self,
        most_us: u64,
        task: Option<usize>,
        at: &mut StepRead,
    ) -> Result<(), StepRefused> {
        // What each pass's wait finds ready, written in place by the pass and lent to its turns,
        // and its claims, each in its face's place of the engine's room: made once for the read,
        // each pass clearing them.
        let mut ready = ReadyRows::none(0);
        let mut claims = Claims::new(&self.claim_room);
        // What each pass's own entry left to call (`Self::session_turn`).
        let mut left = SeatCalls::default();
        loop {
            let led = {
                let Some(mut seat) = self.sit_to_read(most_us) else {
                    return Err(self.reads_nothing());
                };
                if self.run_over(task) {
                    return Err(self.reads_nothing());
                }
                self.open_at_step();
                #[cfg(test)]
                let _inside = ReaderInside::enter(&self.takes);
                let lead = Lead {
                    most_us,
                    task: task.is_some(),
                };
                self.lead(&mut seat, lead, &mut ready, &mut claims, &mut left, at)
            };
            let (read, quiet) = match led {
                ControlFlow::Continue((reading, quiet)) => {
                    let read = self.step_lent(&mut claims, reading.with(&ready));
                    self.give_back(&mut claims);
                    match read {
                        Ok(stepped) => (Ok(()), quiet && stepped),
                        Err(closed) => (Err(closed), false),
                    }
                }
                ControlFlow::Break(read) => (read, false),
            };
            // Made once the read stood up and gave its claims back, so the next read leads while a
            // callback runs: a connection is taken whatever a callback does, as upstream's
            // acceptor runs beside the runtimes that make the calls.
            if let Some(started_ms) = self.make_seat_calls(core::mem::take(&mut left)) {
                self.run_due_tickers(started_ms);
            }
            let again = quiet && task.is_some_and(|run| !self.run_over(Some(run)));
            if read.is_err() || !again {
                return self.read_ends(None, read).map_err(StepRefused::from);
            }
        }
    }

    /// The pass a read leads in the reader's seat (`Self::lead_read`), `own` what the seat holds:
    /// the rows given back since the last pass folded in (`LentSet::fold`), then the pump's one
    /// wait (`Self::pump_wait`) over every face whose row is not lent, at most `lead`'s bound.
    /// The pass walks the rows in the order of the face table: a group's turned
    /// where it lies (`Self::row_turn`), the read in the seat its one reader; a face not lent and
    /// not at rest reached by a try of its read slot, and claimed in `claims` and lent where the
    /// pass owes it a turn (`Self::claim_owed`). Then what the wait found is told and the session's
    /// own entry served (`Self::end_pass`), in the seat, on one thread at a time. `Continue` with
    /// the pass's reading, which its faces are turned at, and whether its wait did not run the
    /// read's whole bound with nothing found and it made no look of a group's row; `Break` with
    /// what the read answers where no face is turned.
    #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
    #[inline(always)]
    fn lead<'s>(
        &'s self,
        own: &mut ReaderOwn,
        lead: Lead,
        ready: &mut ReadyRows,
        claims: &mut Claims<'s, L, C, Abi>,
        left: &mut SeatCalls,
        at: &mut StepRead,
    ) -> ControlFlow<Result<(), SessionClosed>, (PassReading, bool)> {
        own.lent.fold(&self.returned);
        // What a face the last pass claimed sorted behind its steps, made once the read stood up
        // (`Self::step_lent`), is turned before this pass waits, as a pass's own end turns what
        // lands behind its walk (`Self::turn_sorted`).
        #[cfg(feature = "udp-listen")]
        if self.turn_sorted(&own.lent, None, ready).is_err() {
            return ControlFlow::Break(Err(SessionClosed));
        }
        if self.waits_moved.load(Ordering::Relaxed)
            && self.waits_moved.swap(false, Ordering::Acquire)
        {
            own.links_moved();
            own.waits.set(SessionWaits::DIALS_NAMED, false);
        }
        let lent = own.lent;
        let waited = match self.pump_wait(own, lead.task, lead.most_us, ready, lent.rows(), at) {
            ControlFlow::Break(read) => return ControlFlow::Break(read),
            ControlFlow::Continue(waited) => waited,
        };
        let Waited {
            pass,
            #[cfg(feature = "group")]
            awaited_us,
            #[cfg(feature = "group")]
            idle,
        } = waited;
        #[cfg(all(test, feature = "std"))]
        self.hold_input_pass(&pass);
        // A group's row is turned where it lies by the row's one turn, the read in the seat its
        // one reader, which gives it to a thread of the read team where it may go.
        #[cfg(feature = "group")]
        let mut walk = RowWalk::new(awaited_us);
        #[cfg(all(wz_owners, feature = "group"))]
        {
            walk.gives = true;
        }
        #[cfg(feature = "group")]
        let mut quiet = true;
        // A pass that leaves faces to the read that leads next reaches the faces from the row
        // after the last face claimed; the rows are walked in their order, so the walk is cut
        // there.
        let follows = self.follows();
        let from = if follows { own.from } else { 0 };
        let faces = self
            .direct
            .walked()
            .skip_while(move |face| face.at() < from)
            .chain(
                self.direct
                    .walked()
                    .take_while(move |face| face.at() < from),
            );
        for face in faces {
            let marks = &face.words.read.marks;
            #[cfg(feature = "group")]
            if marks.kind() == RowKind::Group {
                // A group's row an owner holds is that owner's to turn.
                #[cfg(wz_owners)]
                if own.lent.holds(face.at()) {
                    continue;
                }
                quiet = false;
                #[cfg(test)]
                self.takes.read_slot_takes.fetch_add(1, Ordering::Relaxed);
                let mut held = face.hold_slot();
                let turned = self.group_turn(face, &mut held.0, &mut walk, pass.now_us);
                #[cfg(wz_owners)]
                if core::mem::take(&mut walk.gave) {
                    own.lent.lend(face.at());
                }
                if turned.is_err() {
                    break;
                }
                continue;
            }
            #[cfg(test)]
            self.takes.face_passes.fetch_add(1, Ordering::Relaxed);
            let at = face.at();
            if marks.kind() != RowKind::Face || marks.rests() || own.lent.holds(at) {
                continue;
            }
            #[cfg(test)]
            self.takes.read_slot_takes.fetch_add(1, Ordering::Relaxed);
            // A slot held by another taker than a read (the close, a callback asking for the
            // next due) is passed over: its face is turned by the next pass.
            let Some(held) = face.try_slot() else {
                continue;
            };
            // A face whose link is up goes to a thread of the read team, which owns it from
            // here on: lent for as long as it does, its slot let go of here and its turns
            // that thread's.
            #[cfg(wz_owners)]
            let was_ownable = self.ownable(face);
            #[cfg(wz_owners)]
            if let Some(on) = face.site.facts().wait().filter(|_| was_ownable) {
                if self.give_owner(at, on) {
                    own.lent.lend(at);
                    continue;
                }
            }
            #[cfg(test)]
            let owed = self.owes_every_face(&pass);
            #[cfg(not(test))]
            let owed = false;
            if !(owed || self.claim_owed(face, &pass)) {
                #[cfg(test)]
                self.takes.quiet_steps.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            if self.leaves_to_follower(claims) {
                continue;
            }
            let claim = Claim {
                face,
                held,
                #[cfg(wz_owners)]
                was_ownable,
            };
            if claims.push(claim).is_ok() {
                own.lent.lend(at);
                if follows {
                    own.from = at.saturating_add(1);
                }
            }
        }
        #[cfg(feature = "udp-listen")]
        self.walk_over();
        // A port's refusal that ends the session closes it, which the read answers as it ends
        // (`Self::read_ends`), the faces claimed turned and given back first.
        let looked = matches!(self.end_pass(own, None, &pass, Some(left)), Ok(true));
        #[cfg(feature = "group")]
        let quiet = quiet && !idle;
        #[cfg(not(feature = "group"))]
        let quiet = true;
        ControlFlow::Continue((
            PassReading {
                now_us: pass.now_us,
                now_ms: pass.now_ms,
                every: pass.every,
                marked: false,
            },
            quiet && !looked,
        ))
    }

    /// Whether a test made a pass owe every face it reaches a turn (`Takes::owes_every_face`):
    /// a pass whose wait found a link's input, never one the session's wake alone ended, so reads
    /// that leave faces to each other do not wake each other on and on.
    #[cfg(all(test, wz_leaders, any(feature = "listen", feature = "group")))]
    fn owes_every_face(&self, pass: &QuietPass<'_>) -> bool {
        self.takes.owes_every_face.load(Ordering::Relaxed) && Self::found_input(pass)
    }

    /// Hold a pass whose wait found a link's input in the seat while a test holds such passes
    /// (`Takes::holds_input_passes`), told as held (`Takes::input_pass_held`): what the test does
    /// then, another read coming to wait for the seat, comes before the pass claims its faces.
    #[cfg(all(
        test,
        feature = "std",
        wz_leaders,
        any(feature = "listen", feature = "group")
    ))]
    fn hold_input_pass(&self, pass: &QuietPass<'_>) {
        if !self.takes.holds_input_passes.load(Ordering::SeqCst) || !Self::found_input(pass) {
            return;
        }
        self.takes.input_pass_held.store(true, Ordering::SeqCst);
        while self.takes.holds_input_passes.load(Ordering::SeqCst) {
            std::thread::sleep(core::time::Duration::from_millis(1));
        }
    }

    /// Run the hold a test set for the walk of a pass after its turn of `face`, a quiet face
    /// (`hold_walk_with`), told as held (`Takes::walk_held`): what the test sends from it lies on
    /// the socket before the walk turns the rows after `face`.
    #[cfg(all(test, feature = "std", feature = "threads", feature = "udp-listen"))]
    fn hold_walk(&self, face: &DirectFace<L, C, Abi>) {
        if !Self::face_quiet(face) {
            return;
        }
        if let Some(hold) = walk_hold() {
            self.takes.walk_held.store(true, Ordering::SeqCst);
            hold();
        }
    }

    /// Whether the wait of `pass` found a face's input, not only the session's wake.
    #[cfg(all(test, wz_leaders, any(feature = "listen", feature = "group")))]
    fn found_input(pass: &QuietPass<'_>) -> bool {
        !pass.ready.is_empty()
    }

    /// Whether the read task's team leads and follows on the reader's seat (`read-team`): a team
    /// whose stack made it no set has threads past its first that come to the seat. A team whose
    /// threads past the first own faces (`owners`) has none, each waiting on its own set.
    #[cfg(all(
        wz_leaders,
        feature = "read-team",
        any(feature = "listen", feature = "group")
    ))]
    #[inline(always)]
    fn team_follows(&self) -> bool {
        self.followers.load(Ordering::Acquire)
    }

    /// Whether a pass leaves the faces it owes a turn past its first to the read that leads next
    /// (`Self::leaves_to_follower`): a team that leads and follows always (`Self::team_follows`),
    /// and any read while another read waits for the seat (`seat::ReaderSeat::waiting`), as a read of
    /// the program's beside another of the program's does. A read with none waiting claims every
    /// face its pass owes a turn, so it waits on none it could step, and the faces it steps hand
    /// out what they read in the order of their rows.
    #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
    #[inline(always)]
    fn follows(&self) -> bool {
        #[cfg(feature = "read-team")]
        if self.team_follows() {
            return true;
        }
        self.seat.waiting() > 0
    }

    /// Whether a pass that claimed a face already leaves the next face it owes a turn to the read
    /// that leads the next pass (`Self::follows`), read at that face: the read that waits for the
    /// seat leads it as this one stands up, or one that comes to the seat later, and steps the face
    /// while this one steps its own, as upstream's receive tasks of two links run on two threads at
    /// once. A face claimed here would wait behind the callbacks of the face stepped before it, and
    /// a read that came to the seat after the claim could not step it, so a link beside a callback
    /// that blocks would wait for that callback. A team's pass claims one face whether or not a
    /// thread of it waits at that moment. A face is stepped by the read holding its slot alone, so
    /// what one face brings is handed out in the order it came whichever read steps it. The face
    /// left unclaimed has its slot let go of; the session's wake is woken once, so the next pass's
    /// wait ends at once for input the face's link holds already as for input its stack holds
    /// (`Self::step_owed`), and with no other read to lead it the read task leads it once it has
    /// stepped its own. The next pass reaches the faces from the row after the one claimed
    /// (`ReaderOwn::from`), so each face owed a turn is claimed in turn however many are.
    #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
    #[inline(always)]
    fn leaves_to_follower(&self, claims: &Claims<'_, L, C, Abi>) -> bool {
        if claims.is_empty() || !self.follows() {
            return false;
        }
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
        #[cfg(test)]
        self.takes
            .faces_left_to_followers
            .fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Whether the pass at `pass`'s reading owes `face` a turn, its read slot held: a look, where
    /// its life's entry came by the reading or its link's end is over, or a step of its pump
    /// (`Self::step_owed`), as [`Self::row_turn`] reads them. A face owed neither is not
    /// claimed: its slot is let go of in the seat, and no other read is woken for it.
    #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
    #[inline(always)]
    fn claim_owed(&self, face: &DirectFace<L, C, Abi>, pass: &QuietPass<'_>) -> bool {
        pass.now_us >= face.words.read.due.life_us() || Self::look_unwaited(face) || {
            let read = face.site.facts().read();
            self.step_owed(face, pass, read, self.step_due(face, pass))
        }
    }

    /// The turns of the faces a read claimed in the pass it led (`Self::lead`), made once it stood
    /// up, at the pass's reading `pass`, with no other read stepping any of them: each claimed
    /// face's slot is held from the claim to the give-back. Each face is turned by its one turn
    /// (`Self::row_turn`), whichever pass claimed it. Then the timers the turns moved settled, the
    /// session's own entry served where the turns brought its due (`Self::serve_stepped`), and
    /// what the faces read handed out. Whether every turn was a step with no look; `Err` where
    /// the session ended or closed at a turn, the faces past it not turned.
    #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
    #[inline(never)]
    fn step_lent(
        &self,
        claims: &mut Claims<'_, L, C, Abi>,
        pass: QuietPass<'_>,
    ) -> Result<bool, SessionClosed> {
        let mut read = Ok(());
        let mut walk = RowWalk::new(
            #[cfg(feature = "group")]
            None,
        );
        for claim in claims.iter_mut() {
            let face: &DirectFace<L, C, Abi> = claim.face;
            #[cfg(test)]
            let _stepping = RowStepping::enter(&self.takes, face.at());
            #[cfg(feature = "udp-listen")]
            self.walk_reaches(face.at());
            read = self.row_turn(face, &mut claim.held.0, &mut walk, &pass);
            #[cfg(all(test, feature = "std", feature = "udp-listen"))]
            self.hold_walk(face);
            if read.is_err() {
                break;
            }
        }
        #[cfg(feature = "udp-listen")]
        self.walk_over();
        self.settle_pass();
        read?;
        if !claims.is_empty() {
            self.serve_stepped(walk.looked_us.unwrap_or(pass.now_us));
        }
        Ok(walk.looked_us.is_none())
    }

    /// The session's own entry after a read's turns of the faces it claimed (`Self::step_lent`),
    /// at `now_us`, the reading they were turned at, where its due came by then
    /// (`Self::session_came`): what the turns moved (a declaration a step read moves a count the
    /// bookkeeping follows) is served by the read that moved it, as the end of a pass of one reader
    /// serves it (`Self::end_pass`). The session's lock orders it with the seat's. A connection
    /// waiting on a port is the seat's to take (`Self::accept_links`), by the pass that found the
    /// port ready.
    #[cfg(all(wz_leaders, any(feature = "listen", feature = "group")))]
    fn serve_stepped(&self, now_us: u64) {
        if !self.session_came(now_us) {
            return;
        }
        let served = {
            let Some(mut held) = self.live() else {
                return;
            };
            let core = &mut held.0;
            // The entries a wait keeps are the seat's, so its next pass is told to put them anew.
            if core.engine.ledger.links_moved(core.seen().moves) {
                self.waits_moved.store(true, Ordering::Release);
            }
            self.serve_session(core, now_us)
        };
        let jobs_due_ms = self.make_seat_calls(served.calls);
        #[cfg(feature = "router")]
        self.carry_router(served.router);
        if let Some(started_ms) = jobs_due_ms {
            self.run_due_tickers(started_ms);
        }
    }

    /// A read that leads a pass of the dial role's row, the one row (`leader_seat`): as the read of
    /// a session that takes faces leads (`Self::lead_read`), the row claimed before the wait, whose
    /// dues its slot holds, and turned whole once the read stood up.
    #[cfg(all(wz_leaders, not(any(feature = "listen", feature = "group"))))]
    #[inline(never)]
    fn lead_read(
        &self,
        most_us: u64,
        task: Option<usize>,
        _at: &mut StepRead,
    ) -> Result<(), StepRefused> {
        let mut claims = Claims::new(&self.claim_room);
        let led = {
            let Some(mut seat) = self.sit_to_read(most_us) else {
                return Err(self.reads_nothing());
            };
            if self.run_over(task) {
                return Err(self.reads_nothing());
            }
            self.open_at_step();
            #[cfg(test)]
            let _inside = ReaderInside::enter(&self.takes);
            self.lead(&mut seat, most_us, &mut claims)
        };
        let read = led.and_then(|()| self.step_lent(&mut claims));
        self.give_back(&mut claims);
        self.read_ends(None, read).map_err(StepRefused::from)
    }

    /// The pass a read leads in the reader's seat where the dial role's face is the only face
    /// (`Self::lead_read`), `own` what the seat holds: the rows given back folded in, the face
    /// claimed by a try of its read slot where it is not lent, then the pump's one wait, on its
    /// input where it was claimed and on the session's alone where another read steps it, which
    /// leaves its rows with nothing told (`Self::one_face_wait`), so the pass takes the session for
    /// its wait and its turn alone. `Err` where the session closed in the wait.
    #[cfg(all(wz_leaders, not(any(feature = "listen", feature = "group"))))]
    #[inline(always)]
    fn lead<'s>(
        &'s self,
        own: &mut ReaderOwn,
        most_us: u64,
        claims: &mut Claims<'s, L, C, Abi>,
    ) -> Result<(), SessionClosed> {
        own.lent.fold(&self.returned);
        let dial = self.direct.dial();
        let held = if own.lent.holds(dial.at()) {
            None
        } else {
            #[cfg(test)]
            self.takes.read_slot_takes.fetch_add(1, Ordering::Relaxed);
            dial.try_slot()
        };
        // The face's input is waited on only where this read turns it: another read's step reads
        // what it holds.
        let mut lent = own.lent;
        if held.is_none() {
            lent.lend(dial.at());
        }
        self.one_face_wait(own, lent.rows(), most_us)?;
        if let Some(held) = held {
            if claims.push(Claim { face: dial, held }).is_ok() {
                own.lent.lend(dial.at());
            }
        }
        Ok(())
    }

    /// The turn of the dial role's face a read claimed in the pass it led (`Self::lead`), made
    /// whole once it stood up (`Self::row_turn`) at the reading of the pass's own entry
    /// (`Self::pass_books`), then what it read handed out and the jobs that entry found due run,
    /// its slot held throughout. A read that claimed nothing turns nothing.
    #[cfg(all(wz_leaders, not(any(feature = "listen", feature = "group"))))]
    #[inline(never)]
    fn step_lent(&self, claims: &mut Claims<'_, L, C, Abi>) -> Result<(), SessionClosed> {
        let Some(claim) = claims.iter_mut().next() else {
            return Ok(());
        };
        let face: &DirectFace<L, C, Abi> = claim.face;
        #[cfg(test)]
        let _stepping = RowStepping::enter(&self.takes, face.at());
        let Some((pass, jobs_due_ms)) = self.pass_books() else {
            return Err(SessionClosed);
        };
        self.row_turn(face, &mut claim.held.0, &mut RowWalk::new(), &pass)?;
        if let Some(started_ms) = jobs_due_ms {
            self.run_due_tickers(started_ms);
        }
        Ok(())
    }

    /// Give back the rows of the faces a read claimed (`claims`) once their turns are done, each
    /// face's slot let go of first, so a row the next leader takes back in is one no read holds.
    /// Where the reader's seat is free, the read sits in it for no time and takes the rows out of
    /// those lent itself: no read leads, so none is woken. Where a read sits there, the rows are
    /// marked given back (`ReturnedRows`), and that read's wait is woken where it leaves out what
    /// a row brings now: an entry of the face's own, input it holds or a write it owes, or a due
    /// before the wait ends.
    #[cfg(wz_leaders)]
    fn give_back(&self, claims: &mut Claims<'_, L, C, Abi>) {
        if claims.is_empty() {
            return;
        }
        let back = self.returning(claims);
        if let Some(mut own) = self.seat.sit(self) {
            own.lent.give_back(&back.rows);
            return;
        }
        self.back_off_seat(&back);
    }

    /// What a read gives back of the faces it claimed (`Self::give_back`), each face's slot let
    /// go of: their rows, whether one brings what a wait that leaves it out would miss (an entry
    /// of the face's own, input it holds, a write it owes), and the earliest of their dues.
    #[cfg(wz_leaders)]
    fn returning(&self, claims: &mut Claims<'_, L, C, Abi>) -> Returning {
        let mut back = Returning {
            rows: LentSet::new(),
            brings: false,
            due_us: u64::MAX,
        };
        for claim in claims.iter() {
            let face = claim.face;
            // A face whose link came up in its turn goes to a thread of the read team now, as a
            // pass gives it. Its row stays lent, as the walk leaves what it gives.
            #[cfg(wz_owners)]
            if !claim.was_ownable && self.gives_up(claim) {
                continue;
            }
            back.rows.lend(face.at());
            let facts = face.site.facts();
            // Where faces are found quiet a face names its own entry of the wait; elsewhere the
            // dial role's link has one while its session stands.
            #[cfg(any(feature = "listen", feature = "group"))]
            let entry = facts.wait().is_some();
            #[cfg(not(any(feature = "listen", feature = "group")))]
            let entry = facts.read().established;
            #[cfg(wz_runtime_link_owes)]
            let entry = entry || facts.owes_write();
            back.brings |= entry || facts.read().holds_input;
            back.due_us = back.due_us.min(self.row_due_us(face));
        }
        // Each face's slot is let go of before its row is given back.
        claims.clear();
        back
    }

    /// What a claim of the first row's face does in the engine's room, for a test whose session
    /// reads nothing meanwhile: whether it was claimed, whether it lies in its row's place of the
    /// room, whether the face's read slot was held while it was, whether a clear let the slot go,
    /// and whether a drop of the claims did; `None` where the slot was held as the test began.
    #[cfg(all(
        test,
        feature = "std",
        wz_leaders,
        feature = "listen",
        feature = "query",
        feature = "queryable"
    ))]
    pub(crate) fn claim_in_room(&self) -> Option<[bool; 5]> {
        let face = self.first_row();
        let at = face.at();
        let claim = |held| Claim {
            face,
            held,
            #[cfg(wz_owners)]
            was_ownable: false,
        };
        let mut claims = Claims::new(&self.claim_room);
        let claimed = claims.push(claim(face.try_slot()?)).is_ok();
        let in_room = claims.iter().map(core::ptr::from_ref).eq(self
            .claim_room
            .place(at)
            .map(|place| place.as_ptr().cast_const()));
        let held = face.try_slot().is_none();
        claims.clear();
        let cleared = face.try_slot().is_some();
        let again = claims.push(claim(face.try_slot()?)).is_ok();
        drop(claims);
        let dropped = again && face.try_slot().is_some();
        Some([claimed, in_room, held, cleared, dropped])
    }

    /// The rows of `back` given back while a read sits in the seat: marked given back, and that
    /// read's wait woken where it leaves out what a row brings now or a due before the wait ends.
    #[cfg(wz_leaders)]
    fn back_off_seat(&self, back: &Returning) {
        if let Some(ends_us) = self.returned.give_back(&back.rows) {
            if back.brings || back.due_us < ends_us {
                if let Some(waker) = &self.reader_wake {
                    waker.wake_by_ref();
                }
            }
        }
    }

    /// Whether `face`, whose read slot the read in the seat holds, may go to a thread of the read
    /// team (`owners`): its link is up and its turns ask nothing a readiness set cannot wait for.
    /// A link whose reading stopped for room, one whose end is over and, with the engine's router,
    /// one the router does not read now stay with the seat, whose wait leaves their input out
    /// until it may be read: a set would find it ready at every wait. A link that waits for a
    /// receive buffer or for the holder of its face's place stays its owner's
    /// (`Self::owner_waits_on`), so what it reads after is handed out by an owner and not in the
    /// seat, which a callback that blocks would hold. So does a link that reads its
    /// port's socket (`DirectFace::shares_port`): a set holds a socket once, under one face's key,
    /// and on Windows on one port alone, while any reader of it takes what came for the others.
    #[cfg(wz_owners)]
    fn ownable(&self, face: &DirectFace<L, C, Abi>) -> bool {
        #[cfg(feature = "router")]
        if face.words.gated.load(Ordering::Acquire) {
            return false;
        }
        if face.words.shares_port.load(Ordering::Relaxed) {
            return false;
        }
        let read = face.site.facts().read();
        read.established && !read.reads_stopped && !face.words.owes.word().link_over()
    }

    /// Have the owner's `set` wait for what the link of `face`, just turned, is waited on for, held
    /// as `owned` by the entry `on` under the key `base` names its row by: its input, and its room
    /// too where it owes a write or its reader owes what it had no room for, unless the holder of
    /// the face's place wakes the owner for that. A link whose input waits for a receive buffer is
    /// let go of by the set, which would find it ready at every wait: whether it is, the face then
    /// turned at each look until a buffer is free.
    #[cfg(wz_owners)]
    fn owner_waits_on(
        face: &DirectFace<L, C, Abi>,
        owned: &mut super::owners::Owned,
        on: wz_runtime_coop::session_drive::WaitOn,
        base: usize,
        set: &dyn wz_runtime_coop::session_drive::ReadySet,
    ) -> bool {
        let facts = face.site.facts();
        let read = facts.read();
        if read.waits_for_buffer {
            set.let_go(on);
            (owned.on, owned.room) = (None, false);
            return true;
        }
        #[cfg(wz_runtime_link_owes)]
        let owes = facts.owes_write();
        #[cfg(not(wz_runtime_link_owes))]
        let owes = false;
        let room = (owes || read.waits_for_room) && !Self::waits_for_place(read);
        if room != owned.room && set.hold(on, base.wrapping_add(owned.at), room) {
            owned.room = room;
        }
        false
    }

    /// Give the face of `claim`, a read's in the seat, to a thread of the read team where its turn
    /// left it ownable (`Self::ownable`) with an entry of its own (`Self::give_owner`).
    #[cfg(wz_owners)]
    fn gives_up(&self, claim: &Claim<'_, L, C, Abi>) -> bool {
        let face = claim.face;
        self.ownable(face)
            && face
                .site
                .facts()
                .wait()
                .is_some_and(|on| self.give_owner(face.at(), on))
    }

    /// Give the face of row `at`, whose link's own entry of a wait is `on`, to the pool's owner
    /// holding the fewest faces (`owners`): the row is marked that owner's, which holds the link
    /// in its set at its first turn of it, or to the receive task of its path, whose set holds the
    /// link by `on` at once. Made under the read task's lock, which a stop moves the run
    /// under, so a face is given in the run the stop takes back. `false` where the stack makes
    /// no set, the session has one reader (its `concurrent-reads` policy off), the read gives no
    /// face (`ReadTask::gives_faces`), the session closed, or the pool has no owner for the face:
    /// it stays with the seat.
    #[cfg(wz_owners)]
    fn give_owner(&self, at: usize, on: wz_runtime_coop::session_drive::WaitOn) -> bool {
        // A stack that makes no set has its faces read by a team of leaders (`start_reader`).
        if !self.makes_owner_sets() {
            return false;
        }
        // An owner reads its faces beside the seat, which a session that has one reader
        // (`Self::has_one_reader`) does not admit.
        if self.sole_reader {
            return false;
        }
        let reader = super::lock(&self.reader);
        let run = self.run_now();
        // A face of a path that runs a task goes to that task alone, never to the pool, whoever
        // reads the seat.
        #[cfg(feature = "link-tasks")]
        if let Some(given) = self.give_path(at, on, run) {
            return given;
        }
        // An owner of the pool reads the entry itself as it takes the row in
        // (`Owned::held_by`); a path's task alone is handed it.
        #[cfg(not(feature = "link-tasks"))]
        let _ = on;
        if !reader.as_ref().is_some_and(|task| task.gives_faces(run))
            || self.closed.load(Ordering::Acquire)
        {
            return false;
        }
        let given = self.reached(|of| self.pool().give(of, run, at));
        drop(reader);
        #[cfg(test)]
        if given {
            self.takes.faces_owned.fetch_add(1, Ordering::Relaxed);
        }
        given
    }

    /// Make the pool's owners for a start of the session's read that gives its faces to them
    /// (`OwnerPool::open_owners`): `false` where the host gave no thread or the stack no set.
    /// Nothing is made, and `true` answered, where the faces go to no owner: a stack that makes
    /// no set, or a session of one reader.
    #[cfg(wz_owners)]
    pub(super) fn open_owners(&self) -> bool {
        !self.makes_owner_sets()
            || self.sole_reader
            || self.reached(|of| self.pool().open_owners(of))
    }

    /// `with` this session as the pool reaches it: held by a hold of the engine, and an owner made
    /// at its start given a set of the session's stack.
    #[cfg(wz_owners)]
    fn reached<R>(&self, with: impl FnOnce(super::owners::SessionReach<'_>) -> R) -> R {
        let reach = || self.hold().map(super::hold::EngineHold::into_reach);
        let made = || wz_runtime_coop::session_drive::LinkWaits::ready_set(self.rooms.waits());
        with(super::owners::SessionReach {
            session: self.pooled_at(),
            owners: &self.owners,
            reach: super::owners::HoldSession::new(&reach),
            made: super::owners::MakeSet::new(&made),
        })
    }

    /// The calls `calls` a pass left that this thread makes: none where an owner of the pool takes
    /// them (`Self::give_calls`); else these, with any the session's record notes still, left by
    /// an owe whose entry a stop took back (`OwnerPool::reclaim`) or by a give an owner refused.
    #[cfg(wz_owners)]
    fn owe_calls(&self, calls: SeatCalls) -> SeatCalls {
        if !calls.is_empty() {
            if self.give_calls(calls) {
                return SeatCalls::default();
            }
        } else if !self.owners.owes() {
            return calls;
        }
        calls.with(self.owners.take_owed())
    }

    /// Note `calls` in the session's record and have an owner of the pool make them
    /// (`OwnerPool::owe`), where the calling thread is the seat's and the read task gives its
    /// faces to the pool (as `Self::give_owner` asks, under the read task's lock, so an owe is
    /// made in the run a stop takes back). `false` on an owner's thread, which makes its own, and
    /// where the pool has no owner for them: the caller makes them.
    #[cfg(wz_owners)]
    fn give_calls(&self, calls: SeatCalls) -> bool {
        if !self.makes_owner_sets() || self.sole_reader || self.owner_turns_here() {
            return false;
        }
        let reader = super::lock(&self.reader);
        let run = self.run_now();
        if !reader.as_ref().is_some_and(|task| task.gives_faces(run))
            || self.closed.load(Ordering::Acquire)
        {
            return false;
        }
        self.owners.owe(calls);
        let owed = self.reached(|of| self.pool().owe(of));
        drop(reader);
        #[cfg(test)]
        if owed {
            self.takes.calls_owed.fetch_add(1, Ordering::Relaxed);
        }
        owed
    }

    /// Make the calls the session's seat left to an owner (`Self::give_calls`), on the owner's
    /// thread in a turn of the session (`OwnerPool::owe`), with no lock held.
    #[cfg(wz_owners)]
    pub(super) fn make_owed_calls(&self) {
        if let Some(started_ms) = self.make_seat_calls(SeatCalls::default()) {
            self.run_due_tickers(started_ms);
        }
    }

    /// Whether the stack makes readiness sets, so the session's faces go to the pool's owners as
    /// each link is up and its read task is the seat alone (`owners`); elsewhere a team of reads
    /// that lead and follow each other reads them (`Session::start_reader`). A test can have it
    /// make none (`Takes::no_owner_sets`), as a host whose waits make none.
    #[cfg(wz_owners)]
    pub(super) fn makes_owner_sets(&self) -> bool {
        #[cfg(test)]
        if self.takes.no_owner_sets.load(Ordering::Relaxed) {
            return false;
        }
        wz_runtime_coop::session_drive::LinkWaits::makes_ready_sets(self.rooms.waits())
    }

    /// The pool of owners the session gives its faces to: the process's, or one a test gave it
    /// (`Self::use_pool`).
    #[cfg(wz_owners)]
    pub(crate) fn pool(&self) -> &'static super::owners::OwnerPool {
        #[cfg(test)]
        {
            let given = self.test_pool.load(Ordering::Acquire);
            // SAFETY: a pool a test gives is leaked for the rest of the process.
            if let Some(pool) = unsafe { given.as_ref() } {
                return pool;
            }
        }
        &super::owners::PROCESS
    }

    /// Give the session's faces to `pool` from the next start of its read task on, not the
    /// process's: a test that counts an owner's work alone, or names a width of its own.
    #[cfg(all(
        test,
        feature = "std",
        wz_owners,
        any(
            all(
                feature = "listen",
                any(
                    all(feature = "query", feature = "queryable", feature = "threads"),
                    feature = "driven-reader",
                    all(feature = "quic", feature = "push")
                )
            ),
            all(feature = "group-host", target_os = "linux"),
            all(feature = "threads", feature = "model")
        )
    ))]
    pub(crate) fn use_pool(&self, pool: &'static super::owners::OwnerPool) {
        // The session's seat holds whether it started a read in a pool, and that pool counts it
        // until it closes (`OwnerPool::open_owners`): moved to another, it is counted there at its
        // next start and no more in the one it leaves. Kept counted there, the seat said the new
        // pool counted it too, and that pool's owners ended before its faces came. A session that
        // never started a read is counted nowhere, and the pool it leaves is not locked: a model
        // checker's run moves a session opened in it before any start, and the process's pool is
        // the other tests'.
        if self.reader_run.load(Ordering::Acquire) != 0 {
            self.pool().close_owners(&self.owners);
        }
        self.test_pool
            .store(core::ptr::from_ref(pool).cast_mut(), Ordering::Release);
    }

    /// The rows of the session's groups a thread of the read team may hold, each as that thread
    /// takes it, its first turn owed.
    // Read by the host's group's tests alone (`tests::host_group`), built where they are.
    #[cfg(all(
        test,
        wz_owners,
        feature = "std",
        feature = "group-host",
        target_os = "linux"
    ))]
    pub(crate) fn groups_to_own(&self) -> Vec<super::owners::Owned> {
        self.direct
            .group_rows()
            .filter_map(|(at, row)| {
                let held = row.try_slot()?;
                let on = self.group_entry(row, &held.0)?;
                Some(super::owners::Owned {
                    at,
                    on: Some(on),
                    room: false,
                    owed: true,
                })
            })
            .collect()
    }

    /// Where the engine lies: what the session names itself by to the pool.
    #[cfg(wz_owners)]
    pub(super) fn pooled_at(&self) -> usize {
        core::ptr::from_ref(self) as usize
    }

    /// Wake the owner of row `at`, where one owns it: what was armed for the face from another
    /// thread is read by its owner once its wait ends. Whether one owns it; where none does the
    /// face is the seat's to read.
    #[cfg(wz_owners)]
    pub(super) fn wake_owner(&self, at: usize) -> bool {
        let Some(member) = self.owners.owner_of(at) else {
            return false;
        };
        #[cfg(feature = "link-tasks")]
        if self.wake_path_task(member) {
            return true;
        }
        self.pool().wake(member);
        true
    }

    /// Wake every owner holding a face of the session: what ends their turns of it (the session's
    /// close, its links' end) is read by each once its wait ends.
    #[cfg(wz_owners)]
    pub(super) fn wake_owners(&self) {
        self.pool().wake_session(self.pooled_at());
    }

    /// A waker of every owner holding a face of the session, for the session's cell of its ports'
    /// wake alone (`OwnersWake`).
    #[cfg(all(wz_owners, feature = "quic"))]
    pub(super) fn owners_waker(&self) -> core::task::Waker {
        core::task::Waker::from(alloc::sync::Arc::new(OwnersWake {
            session: NonNull::from(self),
        }))
    }

    /// Whether the calling thread is an owner in a turn of this session: a stop or a start of the
    /// read task from it is refused, as one from the seat's thread is.
    #[cfg(wz_owners)]
    pub(super) fn owner_turns_here(&self) -> bool {
        // A path's task is an owner of the session's faces as a thread of the pool is.
        #[cfg(feature = "link-tasks")]
        if self.paths.runs_here() {
            return true;
        }
        self.pool().turns_here(self.pooled_at())
    }

    /// How many receive buffers the session's links share where they are fewer than the rows of
    /// its faces, whose table counts the joined groups' too: `None` where each face has one.
    #[cfg(all(wz_owners, any(test, feature = "callback-waits")))]
    pub(super) fn shared_receive_buffers(&self) -> Option<usize> {
        #[cfg(all(feature = "push", wz_links_lent))]
        {
            #[cfg(feature = "group")]
            let groups = self.direct.group_rows().count();
            #[cfg(not(feature = "group"))]
            let groups = 0;
            let faces = self.direct.len().saturating_sub(groups);
            let buffers = self.rx_shares.buffers();
            (buffers < faces).then_some(buffers)
        }
        #[cfg(not(all(feature = "push", wz_links_lent)))]
        None
    }

    /// Take the session's faces of the run `run`, of every run with `None`, back from the pool
    /// before a stop of the read task or the close goes on: returns once none is owned, those the
    /// calling thread owned let go of by it here, and each given back to the seat.
    #[cfg(all(wz_owners, not(feature = "task-deadlines")))]
    pub(super) fn reclaim_owned(&self, run: Option<usize>) {
        let back = self.pool().reclaim(self.pooled_at(), run, &self.owners);
        self.back_owned(back);
    }

    /// Take the session's faces of the run `run`, of every run with `None`, back from the pool
    /// before a stop of the read task or the close goes on: returns once none is owned, or `by`
    /// passed, those the calling thread owned let go of by it here, and each taken given back to
    /// the seat. Whether none is owned; a later reclaim of the run takes the rest.
    #[cfg(all(wz_owners, feature = "task-deadlines"))]
    pub(super) fn reclaim_owned(&self, run: Option<usize>, by: Option<os::Deadline>) -> bool {
        let (back, ended) = self.pool().reclaim(self.pooled_at(), run, &self.owners, by);
        self.back_owned(back);
        ended
    }

    /// How many owners hold a face of the session now.
    // Read by the listening host's tests alone (`tests::listen_host`), built where they are.
    #[cfg(all(
        test,
        feature = "std",
        wz_owners,
        feature = "listen",
        feature = "query",
        feature = "queryable"
    ))]
    pub(crate) fn owners_holding(&self) -> usize {
        self.pool().holding(self.pooled_at())
    }

    /// Wake the reader of the link of each face a thread of the read team owns, as a send that
    /// leaves the link owing a write does (`Self::link_reader`): how many.
    // Called by the owned faces' tests alone (`tests::owned_faces`), built where they are.
    #[cfg(all(
        test,
        feature = "std",
        wz_owners,
        feature = "driven-reader",
        feature = "listen",
        feature = "push",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn wake_owned_links_readers(&self) -> usize {
        self.owners
            .given_rows()
            .filter(|&at| self.owners.owner_of(at).is_some())
            .filter_map(|at| self.link_reader(at))
            // Each woken through a clone, the reader made dropped first: a send's waker is a clone.
            .map(|made| {
                let again = made.clone();
                drop(made);
                again.wake();
            })
            .count()
    }

    /// Row `at`, `from`'s of the run `run`, is `to`'s from here on, moved under its read slot:
    /// `false` where the slot is held, which a turn of the face holds, or the row is not `from`'s.
    #[cfg(wz_owners)]
    pub(super) fn hand_owned(&self, at: usize, from: usize, to: usize, run: usize) -> bool {
        let Some(face) = self.direct.get(at) else {
            return false;
        };
        let Some(_held) = face.try_slot() else {
            return false;
        };
        self.owners.hand(at, from, to, run)
    }

    /// Whether row `at` is the owner `member`'s in the run `run`, and that run is the engine's
    /// still. A row's mark holds the run's low bits alone (`owners::RUN_MARKS`), so a row given
    /// as many runs later reads as this run's; the engine's run, read in full after the mark,
    /// tells them apart: the run a mark was written in began before it was written.
    #[cfg(wz_owners)]
    pub(crate) fn owns_now(&self, at: usize, member: usize, run: usize) -> bool {
        self.owners.owns(at, member, run) && !self.run_over(Some(run))
    }

    /// One turn of the faces of the run `run` that the owner `member` holds (`mine`), `set` its
    /// set and `base` plus a row the key its wait answers the row by: a turn of each face the wait
    /// found ready (`came`), that holds input or owes its stack a write, or whose due came, made as
    /// a read that stood up turns the faces it claimed (`Self::step_lent`), each face's read slot
    /// held for its own turn alone. A face no longer the owner's once its slot is held (another owner took
    /// it, or a stop on the owner's thread let go of it) is not turned, and one whose turn left it
    /// no longer the set's to wait on goes back (`Self::keeps_owned`); one that owes its stack a
    /// write is waited on for its room as well until it has written. Over once the run is over,
    /// the session closed or its read failed.
    #[cfg(wz_owners)]
    pub(super) fn own_pass(
        &self,
        member: usize,
        run: usize,
        base: usize,
        mine: &mut super::owners::OwnedRun,
        came_in: &[usize],
        set: &dyn wz_runtime_coop::session_drive::ReadySet,
    ) -> super::owners::Pass {
        #[cfg(test)]
        {
            self.takes.owner_passes.fetch_add(1, Ordering::Release);
            if core::mem::take(&mut mine.waiting) {
                self.takes.owner_waits_ended.fetch_add(1, Ordering::Release);
            }
        }
        let mut gone = LentSet::new();
        if self.run_over(Some(run)) || self.closed.load(Ordering::Acquire) {
            return super::owners::Pass {
                gone,
                wait_ms: None,
            };
        }
        // A face whose slot was held elsewhere is looked at again soon.
        let mut pending = false;
        let due = &self.due;
        let mut now_us = due.now_us();
        let mut stepped = false;
        // Each face is turned under a claim of its own, its slot let go of before the next face's
        // is taken: a callback that blocks in one face's turn holds that face alone, and an owner
        // not in a turn takes the others (`owners`). The claim is made once for the turn and
        // cleared at each face.
        let mut claims = Claims::new(&self.claim_room);
        for owned in mine.faces.iter_mut() {
            let Some(face) = self.direct.get(owned.at) else {
                continue;
            };
            let marks = &face.words.read.marks;
            let came = owned.owed || came_in.contains(&base.wrapping_add(owned.at));
            #[cfg(feature = "group")]
            if marks.kind() == RowKind::Group {
                if !(came || now_us >= self.row_due_us(face)) {
                    continue;
                }
                let Some(mut held) = face.try_slot() else {
                    pending = true;
                    continue;
                };
                if !self.owns_now(owned.at, member, run) {
                    continue;
                }
                // Held by the owner's set from its first turn, under the slot it holds.
                let Some(on) = owned.held_by(|| self.group_entry(face, &held.0), base, set) else {
                    gone.lend(owned.at);
                    continue;
                };
                owned.owed = false;
                if stepped {
                    now_us = due.now_us();
                }
                stepped = true;
                let turned = self.group_turn(face, &mut held.0, &mut RowWalk::new(None), now_us);
                if self.owns_now(owned.at, member, run) {
                    if self.group_entry(face, &held.0) != Some(on) {
                        gone.lend(owned.at);
                    } else {
                        // A group whose step read to its bound may hold more, and its receive half
                        // a datagram it took off the socket already, which no wait finds.
                        owned.owed = held
                            .0
                            .rx()
                            .group()
                            .is_some_and(super::group::GroupPump::read_to_bound);
                    }
                }
                drop(held);
                if turned.is_err() {
                    return super::owners::Pass {
                        gone,
                        wait_ms: None,
                    };
                }
                continue;
            }
            if marks.kind() != RowKind::Face || marks.rests() {
                gone.lend(owned.at);
                continue;
            }
            let facts = face.site.facts();
            #[cfg(wz_runtime_link_owes)]
            let owes = facts.owes_write();
            #[cfg(not(wz_runtime_link_owes))]
            let owes = false;
            // A link the set holds no more waits for a buffer, and one that waits for the holder of
            // its place is woken for by it: neither is among what the wait found.
            let read = facts.read();
            let waits = !(came
                || owned.on.is_none()
                || Self::waits_for_place(read)
                || read.holds_input
                || owes
                || now_us >= self.row_due_us(face));
            // Input a send over the link took off its socket, or a timer of its stack's, is no
            // set's to find.
            #[cfg(feature = "quic")]
            let waits = waits && !self.stack_due_now(face);
            if waits {
                continue;
            }
            #[cfg(test)]
            self.takes.read_slot_takes.fetch_add(1, Ordering::Relaxed);
            let Some(held) = face.try_slot() else {
                pending = true;
                continue;
            };
            if !self.owns_now(owned.at, member, run) {
                continue;
            }
            // Held by the owner's set from its first turn, under the slot it holds.
            let Some(on) = owned.held_by(|| face.site.facts().wait(), base, set) else {
                gone.lend(owned.at);
                continue;
            };
            owned.owed = false;
            // A turn before this one may have run for long in a callback.
            if stepped {
                now_us = due.now_us();
            }
            stepped = true;
            let mut ready = ReadyRows::none(0);
            if came {
                ready.insert(owned.at);
            }
            let claim = Claim {
                face,
                held,
                was_ownable: true,
            };
            if claims.push(claim).is_err() {
                pending = true;
                continue;
            }
            let pass = PassReading {
                now_us,
                now_ms: now_us.saturating_sub(self.epoch_us) / 1000,
                every: false,
                marked: false,
            };
            #[cfg(test)]
            self.takes.owner_steps[0].fetch_add(1, Ordering::Release);
            let read = self.step_lent(&mut claims, pass.with(&ready));
            #[cfg(test)]
            self.takes.owner_steps[1].fetch_add(1, Ordering::Release);
            // Let go of by a stop the turn made on this thread: the set holds it no more.
            if self.owns_now(owned.at, member, run) {
                if claims.iter().any(|claim| self.keeps_owned(claim, on)) {
                    pending |= Self::owner_waits_on(face, owned, on, base, set);
                } else {
                    gone.lend(owned.at);
                }
            }
            // The slot is let go of before a row goes back, so the seat finds it free.
            claims.clear();
            // Closed in the turn, or beside it, the face is the driver's to let go of, which found
            // its slot held here.
            #[cfg(feature = "driven-reader")]
            if self.closed.load(Ordering::Acquire) {
                self.tell_driver_of_the_close();
            }
            if read.is_err() {
                return super::owners::Pass {
                    gone,
                    wait_ms: None,
                };
            }
        }
        let wait_ms = self.owned_wait_ms(&mine.faces, pending);
        #[cfg(test)]
        {
            self.takes.owner_waits.fetch_add(1, Ordering::Release);
            mine.waiting = true;
        }
        super::owners::Pass {
            gone,
            wait_ms: Some(wait_ms),
        }
    }

    /// Whether the face of `claim`, just turned by its owner, stays the owner's: a face of its row
    /// still, not at rest, its link's entry `on`, the one the set holds, and what may go to an
    /// owner (`Self::ownable`). Read under the slot the claim holds.
    #[cfg(wz_owners)]
    fn keeps_owned(
        &self,
        claim: &Claim<'_, L, C, Abi>,
        on: wz_runtime_coop::session_drive::WaitOn,
    ) -> bool {
        let face = claim.face;
        let marks = &face.words.read.marks;
        marks.kind() == RowKind::Face
            && !marks.rests()
            && face.site.facts().wait() == Some(on)
            && self.ownable(face)
    }

    /// The session's clock, which the pool's owners read a turn of the session on
    /// (`owners::PooledSession::now_us`).
    #[cfg(wz_owners)]
    pub(super) fn owners_now_us(&self) -> u64 {
        self.due.now_us()
    }

    /// How long an owner's next wait may be for the faces `mine`: none where one is owed a turn or
    /// holds input already taken from its stack, a millisecond where a face's slot was held
    /// elsewhere, else until the earliest of its faces' dues, at most the session's idle bound.
    #[cfg(wz_owners)]
    fn owned_wait_ms(&self, mine: &[super::owners::Owned], pending: bool) -> u32 {
        let due = &self.due;
        let now_us = due.now_us();
        let mut until_us = now_us.saturating_add(due.idle_wait_us());
        for owned in mine {
            let Some(face) = self.direct.get(owned.at) else {
                continue;
            };
            if owned.owed || face.site.facts().read().holds_input {
                return 0;
            }
            until_us = until_us.min(self.row_due_us(face));
            // A link that owes its stack a write is waited on for its room, and turned at every
            // wait's end: its input waits for that.
            #[cfg(all(feature = "quic", wz_runtime_link_owes))]
            let owes = face.site.facts().owes_write();
            #[cfg(all(feature = "quic", not(wz_runtime_link_owes)))]
            let owes = false;
            #[cfg(feature = "quic")]
            if !owes {
                if let Some(left_ms) = self.stack_due_ms(face) {
                    until_us = until_us.min(now_us.saturating_add(left_ms.saturating_mul(1000)));
                }
            }
        }
        if pending {
            return 1;
        }
        // The owners' set waits in milliseconds: rounded up, never a look short of the due.
        wz_runtime_coop::session_drive::wait_ms(until_us.saturating_sub(now_us))
    }

    /// Give back every row the run `run` still owns once it is over and its faces were taken back
    /// from the pool: a face given to an owner that never took it is the seat's again. A later
    /// run's rows stay its own.
    #[cfg(wz_owners)]
    pub(super) fn back_unowned(&self, run: usize) {
        let mut back = LentSet::new();
        for at in self.owners.given_rows() {
            if self.owners.release_run(at, run) {
                back.lend(at);
            }
        }
        self.back_owned(back);
    }

    /// Give `rows`, owned by a thread of the team until now and their slots let go of, back to
    /// the reads in the seat: in it, where it is free; else marked given back, and the read in the
    /// seat woken, whose wait leaves them out.
    #[cfg(wz_owners)]
    pub(super) fn back_owned(&self, rows: LentSet) {
        if rows.none() {
            return;
        }
        #[cfg(test)]
        self.takes.owned_given_back.fetch_add(
            (0..crate::arena::MAX_FACE_SETS)
                .filter(|&at| rows.holds(at))
                .count(),
            Ordering::Release,
        );
        // A face whose read left its write to the holder of its place writes it once that holder
        // tells its reader (`ReadFacts::waits_for_place`): a holder that let go while the owner
        // still owned the face told the owner, so the seat steps the face at once.
        for at in (0..crate::arena::MAX_FACE_SETS).filter(|&at| rows.holds(at)) {
            if let Some(face) = self.direct.get(at) {
                let read = face.site.facts().read();
                if read.waits_for_buffer || Self::waits_for_place(read) {
                    face.words.read.due.pump.lower(0);
                }
            }
        }
        if let Some(mut own) = self.seat.sit(self) {
            own.lent.give_back(&rows);
        } else {
            self.back_off_seat(&Returning {
                rows,
                brings: true,
                due_us: 0,
            });
        }
        // The driver of a driven read waits with the seat free, on what its last turn gathered
        // before these rows came back, and no hold of the seat says that it does: it is woken
        // after every give-back, which its next turn folds in.
        #[cfg(feature = "driven-reader")]
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
    }

    /// The earliest due of `face`'s row, as a wait over the faces reads it (`Self::face_entries`):
    /// its entries' dues and its link's due word.
    #[inline(always)]
    fn row_due_us(&self, face: &DirectFace<L, C, Abi>) -> u64 {
        let due_us = face.words.read.due.earliest_us();
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            due_us.min(face.word_due_us(self.epoch_us))
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        due_us
    }

    /// The wait of the read in the seat, bounded at `bound` (none for no wait), begins while rows
    /// are lent to other reads' steps (`leader_seat`): its end told to the reads that step them
    /// (`ReturnedRows::begin_wait`), and, where one gave a row back since this read folded them
    /// in, bounded at nothing, so the next pass takes that row in.
    #[cfg(wz_leaders)]
    fn begin_lent_wait(
        &self,
        bound: &mut Option<u64>,
        #[cfg(any(feature = "listen", feature = "group"))] now_us: u64,
    ) {
        let Some(us) = bound else {
            return;
        };
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let now_us = self.lead_clock.now_us();
        let ends_us = now_us.saturating_add(*us);
        if self.returned.begin_wait(ends_us) {
            *us = 0;
        }
    }

    /// The pump of the session's rows, one body for every read, its caller in the reader's seat
    /// and `own` what the seat holds: a wait for the input of the rows or their earliest deadline,
    /// for at most `most_us` microseconds (`Self::pump_wait`), then a turn of each row in the order
    /// of the face table (`Self::row_turn`), a group's where it lies by the same turn, until one
    /// ends the session; then the session's own entry (`Self::end_pass`).
    ///
    /// The read task, of the run `run`, goes on to another pass while its run goes on, its wait was
    /// not an idle one (`Waited::idle`) and the pass made no look, as zenoh-pico's read task reads
    /// again at once. Any other read returns once its pass is done, as zenoh-pico's `zp_read` does.
    /// Each row's read slot is taken under the seat for its turn alone (`Self::seat_slot`). Where
    /// reads lead and follow each other no read is pumped here: each leads a pass of its own
    /// (`Self::lead_read`). The open reads its handshake by the same pump (`Self::open_read`).
    ///
    /// A session whose transport is its group is read by the same pass: its walk meets at most
    /// the dial role's place, which holds no face, and the group's (`super::GROUP_PLACE`), and its
    /// wait is made in the group's receive where the group's half waits there.
    // Out of line: the read task and a program's read call it, and a read asked for a group's
    // JOIN (`Session::send_join_on_groups`): one body for every caller, where a copy for each
    // was the whole walk again.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(never)]
    fn pump(
        &self,
        own: &mut ReaderOwn,
        run: Option<usize>,
        most_us: u64,
        at: &mut StepRead,
    ) -> Result<Took, SessionClosed> {
        #[cfg(all(test, feature = "threads"))]
        let _inside = ReaderInside::enter(&self.takes);
        // What each pass's wait finds ready, written in place by the pass and lent to its turns.
        let mut ready = ReadyRows::none(0);
        let read = loop {
            let Waited {
                pass,
                #[cfg(feature = "group")]
                awaited_us,
                #[cfg(feature = "group")]
                idle,
            } = match self.pump_wait(own, run.is_some(), most_us, &mut ready, NONE_LENT, at) {
                ControlFlow::Break(read) => break read.map(|()| Took::NONE),
                ControlFlow::Continue(waited) => waited,
            };
            let mut walk = RowWalk::new(
                #[cfg(feature = "group")]
                awaited_us,
            );
            let mut read = Ok(());
            for face in self.direct.walked() {
                #[cfg(test)]
                self.takes.face_passes.fetch_add(1, Ordering::Relaxed);
                // A row that holds no face, a group's in a build without groups, and a face at rest
                // (`ReadHalf::marks`) are passed over: the session's own bookkeeping is its own
                // entry's (`Self::end_pass`), not a face's look.
                let marks = &face.words.read.marks;
                if match marks.kind() {
                    RowKind::Free => true,
                    RowKind::Group => cfg!(not(feature = "group")),
                    RowKind::Face => marks.rests(),
                } {
                    continue;
                }
                #[cfg(all(feature = "threads", feature = "udp-listen"))]
                self.walk_reaches(face.at());
                read = self.row_turn(face, &mut self.seat_slot(face).0, &mut walk, &pass);
                #[cfg(all(test, feature = "std", feature = "threads", feature = "udp-listen"))]
                self.hold_walk(face);
                if read.is_err() {
                    break;
                }
            }
            #[cfg(all(feature = "threads", feature = "udp-listen"))]
            self.walk_over();
            self.settle_pass();
            let read = read.and_then(|()| {
                self.end_pass(
                    own,
                    walk.looked_us,
                    &pass,
                    #[cfg(wz_leaders)]
                    None,
                )
            });
            // A face turned after the walk, its input sorted behind it, looked as one the walk
            // turned does.
            let looked = match read {
                Ok(sorted) => sorted || walk.looked_us.is_some(),
                Err(closed) => break Err(closed),
            };
            #[cfg(feature = "group")]
            let looked = looked || idle;
            // A build of one thread has no read task, whose run alone goes on.
            #[cfg(feature = "threads")]
            let goes_on = run.is_some_and(|run| !self.run_over(Some(run)));
            #[cfg(not(feature = "threads"))]
            let goes_on = run.is_some();
            if looked || !goes_on {
                break Ok(walk.took);
            }
        };
        self.read_ends(None, read)
    }

    /// What a read the program made came to, `took` what its steps did: one that took nothing
    /// answers by the flow of its faces' links as well, whether its wait ended before it stepped any
    /// or stepped another. Asked once the read is over, by the one caller that answers by the flow
    /// (`Session::read_took`): a step, a `zp_spin_once` and a drive read none of it. A read a
    /// callback made was refused, and asks no link.
    #[cfg(all(not(feature = "threads"), any(feature = "listen", feature = "group")))]
    pub(super) fn with_unstepped_flows(&self, took: Took) -> Took {
        if took.read() != super::ReadTook::Nothing || self.deliveries.delivers_here() {
            return took;
        }
        // The rows' slots are the sitter's; the seat is free unless a read runs below this one.
        let Some(_seat) = self.sit_to_read(0) else {
            return took;
        };
        let datagrams = self
            .direct
            .walked()
            .any(|face| carries_datagrams(&self.seat_slot(face).0));
        Took::of_step(0, || datagrams)
    }

    /// The read of a session whose one face is the dial role's, its caller in the reader's seat and
    /// `own` what the seat holds, as zenoh-pico's read of a client's transport reads its one socket
    /// (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `_zp_unicast_read`): the face's read
    /// slot held from before the wait to the read's end, one wait on the face's entry and the
    /// session's own (`Self::one_face_wait`), then the pass's books (`Self::pass_books`), the
    /// face's turn (`Self::row_turn`) and the periodic jobs the books found due. One body for
    /// every read: the open's, the program's and the read task's. Where reads lead and follow each
    /// other, each leads a pass of its own (`Self::lead_read`).
    #[cfg(not(any(feature = "listen", feature = "group")))]
    #[inline(never)]
    fn pump(
        &self,
        own: &mut ReaderOwn,
        most_us: u64,
        _at: &mut StepRead,
    ) -> Result<Took, SessionClosed> {
        #[cfg(all(test, feature = "threads"))]
        let _inside = ReaderInside::enter(&self.takes);
        let mut kept = self.seat_slot(self.direct.dial());
        let read = self.one_face_turn(own, &mut kept.0, most_us);
        self.read_ends(Some(&mut *kept), read)
    }

    /// The wait and the turn of [`Self::pump`]'s read, `slot` the face's read slot it holds.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    #[inline(always)]
    fn one_face_turn(
        &self,
        own: &mut ReaderOwn,
        slot: &mut RowRead<L, C, Abi>,
        most_us: u64,
    ) -> Result<Took, SessionClosed> {
        self.one_face_wait(own, NONE_LENT, most_us)?;
        let Some((pass, jobs_due_ms)) = self.pass_books() else {
            return Err(SessionClosed);
        };
        let mut walk = RowWalk::new();
        self.row_turn(self.direct.dial(), slot, &mut walk, &pass)?;
        if let Some(started_ms) = jobs_due_ms {
            self.run_due_tickers(started_ms);
        }
        Ok(walk.took)
    }

    /// The one wait of a read whose one face is the dial role's (`Self::pump`, `Self::lead`), for
    /// at most `most_us` microseconds, made with nothing of the session held over what
    /// `Self::one_face_rows` gathers. Where the face is `lent` to another read's step, the wait's
    /// end is told to that read (`Self::begin_lent_wait`). `Err` once the session closed.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    #[inline(always)]
    fn one_face_wait(
        &self,
        own: &mut ReaderOwn,
        lent: impl RowsLent,
        most_us: u64,
    ) -> Result<(), SessionClosed> {
        #[cfg(wz_leaders)]
        let lends = !lent.none();
        let bound = self.one_face_rows(own, lent, most_us)?;
        if bound.is_none() {
            return Ok(());
        }
        #[cfg(wz_leaders)]
        let mut bound = bound;
        #[cfg(wz_leaders)]
        if lends {
            self.begin_lent_wait(&mut bound);
        }
        #[cfg(test)]
        self.takes.wait(!own.room.is_empty());
        let found =
            wz_runtime_coop::faces::wait_rows(self.rooms.waits(), &mut own.room, bound, sleep_idle);
        #[cfg(wz_leaders)]
        if lends {
            self.returned.end_wait();
        }
        self.mark_dials_answered(&own.room, found);
        Ok(())
    }

    /// The rows of the wait of a read whose one face is the dial role's, put in `own`'s, cleared
    /// first, and the wait's bound (`wait_bound`), as a read makes it (`Self::one_face_wait`) and as
    /// a driver is handed it (`Self::driven_waits`): the face's entry, unless its row is `lent` to
    /// another read's step, and the session's own (`Timing::own_waits`), read under one take of the
    /// session's lock with what is due. `None`, no wait, where the face holds input already or
    /// something is due now: the turn that follows reads the face as it is. A face that waits in its
    /// own loop, and an entry left out for want of room, bound the wait at a look; a timer the face's
    /// stack keeps of its own bounds it at that timer. `Err` once the session closed.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    #[inline(always)]
    fn one_face_rows(
        &self,
        own: &mut ReaderOwn,
        lent: impl RowsLent,
        most_us: u64,
    ) -> Result<Option<u64>, SessionClosed> {
        use wz_runtime_coop::faces::{put_face_entries, wait_bound};
        if self.closed.load(Ordering::Acquire) {
            return Err(SessionClosed);
        }
        let rows = &mut own.room;
        rows.clear();
        let face = Some(self.direct.dial()).filter(|face| !lent.holds(face.at()));
        let put = put_face_entries(rows, face.and_then(|face| self.row_wait(face)));
        #[cfg(test)]
        let put = put.filter(|_| !self.takes.finds_input_held());
        let Some((look, stack_us)) = put else {
            #[cfg(test)]
            self.takes.held_input_reads.fetch_add(1, Ordering::Relaxed);
            return Ok(None);
        };
        #[cfg(test)]
        {
            self.takes.pass_wait_dues.fetch_add(1, Ordering::Relaxed);
            self.takes.pass_gathers.fetch_add(1, Ordering::Relaxed);
        }
        let faces_due_us = face.map_or(u64::MAX, |face| self.row_due_us(face));
        let Some(mut held) = self.live() else {
            return Err(SessionClosed);
        };
        // Marked as a holder that holds no send, so a droppable publish that finds the session
        // held for the wait tries it again at once (`LinkRooms::for_held`).
        let waiting = SendingOn::enter(&self.sending_on, Holder::Waiting);
        let core = &mut held.0;
        let left_us = core.left_us(faces_due_us).min(most_us);
        // Such a session listens on no port, so no port's stack keeps a timer of its own.
        let (session_us, _, beside, left_out) = core.own_waits(rows, lent);
        drop((held, waiting));
        let bound_us = left_us.min(session_us);
        if bound_us == 0 {
            return Ok(None);
        }
        Ok(wait_bound(
            rows,
            lent,
            bound_us.min(stack_us),
            look || left_out,
            beside,
        ))
    }

    /// The pump's one wait over the rows (`Self::pump`), the read task's where `task`, in the
    /// buffer `own` holds: the faces' rows and the session's entries in the seat
    /// (`Self::seat_wait`), for at most `most_us` microseconds, each face whose row is `lent` to
    /// another read's step passed over (`leader_seat`); then the pass's reading, made with nothing of the session held
    /// (`Self::pass_reading`) at `now_us`: the clock as the wait was gathered, or as it ended where
    /// one was made. `Break` with what the read answers where its rows are not turned
    /// (the session closed); `Continue` with what the wait leaves their turn, a value handed
    /// straight to it and kept by nothing.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn pump_wait<'r>(
        &self,
        own: &mut ReaderOwn,
        task: bool,
        most_us: u64,
        ready: &'r mut ReadyRows,
        lent: impl RowsLent,
        at: &mut StepRead,
    ) -> ControlFlow<Result<(), SessionClosed>, Waited<'r>> {
        // Only a test reads which read's wait this is.
        #[cfg(not(test))]
        let _ = task;
        // What is sorted from here on is stepped by the walk after the wait.
        #[cfg(all(feature = "threads", feature = "udp-listen"))]
        self.walk_at.store(0, Ordering::Relaxed);
        // What the last look left is this read's to move.
        if tells_what_is_held(self.rooms.waits()) {
            self.quiet.clear();
        }
        // A step that waits for nothing asks its links' stack first, and gathers a wait only for
        // what that could not tell.
        if most_us == 0 && tells_what_is_held(self.rooms.waits()) && own.asks_links() {
            match self.step_asks(own, lent, ready, at) {
                StepFinds::Nothing => {
                    #[cfg(test)]
                    self.takes.passes_ended.fetch_add(1, Ordering::Release);
                    return ControlFlow::Break(Ok(()));
                }
                StepFinds::Owed => {
                    let Some(reading) = self.pass_reading(false, at.now_us) else {
                        return ControlFlow::Break(Err(SessionClosed));
                    };
                    // The last wait's marks: this pass was given none.
                    #[cfg(feature = "listen")]
                    {
                        own.ports = PortsFound::NONE;
                    }
                    #[cfg(feature = "scout-answer")]
                    {
                        own.waits.set(SessionWaits::SCOUTS, false);
                    }
                    own.waits.set(SessionWaits::DIALS_NAMED, false);
                    let ready: &ReadyRows = ready;
                    return ControlFlow::Continue(Waited {
                        pass: reading.with(ready),
                        #[cfg(feature = "group")]
                        awaited_us: None,
                        #[cfg(feature = "group")]
                        idle: false,
                    });
                }
                StepFinds::Untold => {}
            }
        }
        let now_us = &mut at.now_us;
        // Where the one input the read would wait on is a group's, the group's step waits in
        // its receive instead, for as long.
        #[cfg(feature = "group")]
        let mut awaited_us = None;
        #[cfg(test)]
        let held_input = self.takes.held_input_reads.load(Ordering::Relaxed);
        let Some((bound, quiet)) = self.seat_wait(
            own,
            lent,
            most_us,
            #[cfg(feature = "group")]
            &mut awaited_us,
            now_us,
        ) else {
            return ControlFlow::Break(Err(SessionClosed));
        };
        // A wait on entries, which a wait that is none, and a sleep, are not.
        #[cfg(any(
            test,
            wz_tx_coalesce,
            all(feature = "group", not(feature = "multicast-beside-unicast"))
        ))]
        let on = bound.is_some() && !own.room.is_empty();
        #[cfg(test)]
        self.takes.wait(on);
        #[cfg(feature = "group")]
        let waits = awaited_us.is_none();
        #[cfg(not(feature = "group"))]
        let waits = true;
        // The read task's wait is a quiet pass's where every face it turns that does not
        // rest is quiet (`Self::faces_all_quiet`), which a test counts. A read that found input
        // held already makes none: it reads that input at once, and is no poll.
        #[cfg(test)]
        let counts = waits
            && task
            && self.takes.held_input_reads.load(Ordering::Relaxed) == held_input
            && self.faces_all_quiet()
            && self.takes.quiet_wait_of(bound);
        // A wait that leaves out the faces lent to other reads' steps tells them when it ends, so
        // a read that gives a face back wakes it only where the face is to be in it
        // (`Self::give_back`).
        #[cfg(wz_leaders)]
        let lends = waits && !lent.none();
        // How many entries, from the first, the wait found ready: every one of a wait on entries
        // not made (a group's receive waits instead), none of a wait that is none.
        let found = if waits {
            use wz_runtime_coop::faces::wait_rows;
            #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
            self.rest_groups_on_their_input();
            // Where the group is the transport, only a wait on entries names the groups': one that
            // is none, which such a read makes where it waits in the group's receive or something
            // is due now, owes them nothing yet.
            #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
            if on {
                self.rest_groups_on_their_input();
            }
            #[cfg(wz_leaders)]
            let mut bound = bound;
            #[cfg(wz_leaders)]
            if lends {
                self.begin_lent_wait(&mut bound, *now_us);
            }
            #[cfg(wz_tx_coalesce)]
            let _waiting = on.then(|| WakeWait::enter(&self.readers_waiting));
            let found = wait_rows(self.rooms.waits(), &mut own.room, bound, sleep_idle);
            #[cfg(wz_leaders)]
            if lends {
                self.returned.end_wait();
            }
            found
        } else {
            bound.map_or(0, |_| own.room.len())
        };
        #[cfg(test)]
        if counts {
            self.takes.quiet_wait_ended(found > 0);
        }
        let waited = waits && bound.is_some_and(|us| us > 0);
        // A wait that ended has the clock read anew, for the pass or for a caller that counts from
        // the wait's end.
        if waited {
            *now_us = self.due.now_us();
        }
        // What the wait found is marked where its readers read it: nothing after the wait reads
        // the rows, and no take of the session tells it. A read that ends here has no reader of it.
        let looks = quiet.is_some() && waits;
        #[cfg(feature = "group")]
        let ends = !self.joins_groups;
        #[cfg(not(feature = "group"))]
        let ends = true;
        let brings = !(looks && ends && found == 0) && self.mark_found(own, found, ready);
        // Whether the wait found nothing, with nothing owed and nothing due by its end as it was
        // gathered. What came due since is the next read's, whose wait is then a look; what moved
        // a due meanwhile rang the session's wake, an entry the wait found. A look finds nothing
        // in that wake alone, which a program that moves the clock rings at each move: the dues
        // were read by that clock as the look was gathered, and what a ring leaves stands in the
        // words the next gather reads. Only a wait that took time has them read again.
        let idle = looks && (found == 0 || !waited && !brings);
        // Nothing to read, to write or to look at: the read ends where it waited, with no row
        // reached and nothing of the session held, as zenoh-pico's read returns at its socket's
        // timeout. The read task reads again.
        if idle {
            #[cfg(test)]
            if task {
                self.takes.bound_ends.fetch_add(1, Ordering::Relaxed);
            }
            if ends {
                #[cfg(test)]
                self.takes.passes_ended.fetch_add(1, Ordering::Release);
                // A look of no time read each row's due by the clock the report counts from. A
                // wait moved the clock, and a row lent to another read has its due from there.
                if !waited && lent.none() {
                    at.left_us = quiet.and_then(core::num::NonZeroU64::new);
                }
                return ControlFlow::Break(Ok(()));
            }
        }
        // A wait made on no entry has every face read as ready.
        let every = bound.is_none() || own.room.is_empty();
        // The rows are turned from here on, which may answer a dial the entries name.
        own.waits.set(SessionWaits::DIALS_NAMED, false);
        // The pass's reading, made with nothing of the session held, as zenoh-pico's read task
        // reads its peers with no look at their leases. A session closed meanwhile turns no row.
        let pass = match self.pass_reading(every, *now_us) {
            Some(reading) => {
                let ready: &ReadyRows = ready;
                reading.with(ready)
            }
            None => return ControlFlow::Break(Err(SessionClosed)),
        };
        ControlFlow::Continue(Waited {
            pass,
            #[cfg(feature = "group")]
            awaited_us,
            #[cfg(feature = "group")]
            idle,
        })
    }

    /// What a step bounded at nothing finds of the session, asked of its links' stack with no lock
    /// and no wait gathered. `ready` is left the rows whose links hold something, and `at` the
    /// clock the dues were read by, with how long from there nothing is due where nothing was found.
    ///
    /// Each link is asked by itself (`LinkWaits::holds`), and each row's dues and facts are read as
    /// a gather reads them (`Self::face_entries`), whatever the last wait was gathered after. The
    /// steps after it are left the bits of everything it asked (`SessionWaits::MARKED`) where the
    /// entries of the last wait name the same. An entry the stack keeps no word of stands as long as
    /// it does, so `own` keeps that it does and the steps after ask no more.
    ///
    /// No input is lost between two steps that find nothing: a link's word stands from the input
    /// until a read leaves the link with none, so what this look came too early for the next one
    /// finds, and no waker is kept for it. The session's wake is passed over for the same reason:
    /// what a ring is for stands in the words read here.
    ///
    /// `StepFinds::Untold` wherever a gathered wait may find what these words do not tell: the
    /// session's entries are to be put anew, a row is lent to another read, a port or a dial's
    /// answer came, a link waits for a buffer or for room, the stack keeps no word of an entry, or
    /// the rows tell something else than the last wait was gathered after.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(never)]
    fn step_asks(
        &self,
        own: &mut ReaderOwn,
        lent: impl RowsLent,
        ready: &mut ReadyRows,
        at: &mut StepRead,
    ) -> StepFinds {
        use wz_runtime_coop::faces::{FaceEntry, FacesNamed};
        use wz_runtime_coop::session_drive::{LinkHolds, LinkWaits, WaitOn};
        #[cfg(test)]
        self.takes.links_asked.fetch_add(1, Ordering::Relaxed);
        if !lent.none() || !self.dial_opened.load(Ordering::Relaxed) {
            return StepFinds::Untold;
        }
        #[cfg(test)]
        if self.takes.hooks_a_wait() {
            return StepFinds::Untold;
        }
        // Before anything is read: what is moved from here on is the next step's to ask.
        self.stirred.begin_look();
        // A face the router does not read now is passed over as a lent one is.
        #[cfg(feature = "router")]
        let lent = self.gated_rows(lent);
        // One reading a step: a look after the turn counts from the one the turn was made at, as
        // the step's report does.
        if at.now_us == 0 {
            at.now_us = self.due.now_us();
        }
        own.waits.set(SessionWaits::MARKED, false);
        let waits = self.rooms.waits();
        // The bits of everything asked, `None` once one is marked in no word.
        let mut marks = Some(0);
        let asked = |marks: &mut Option<u32>, on: WaitOn| {
            *marks = marks.zip(waits.mark_of(on)).map(|(all, bit)| all | bit);
            waits.holds(on)
        };
        // A face's entry of the last wait is passed over: its row is read below.
        let found = own
            .room
            .iter()
            .filter(|entry| entry.face_row().is_none() || !entry.input)
            .filter(|entry| !matches!(entry.on, WaitOn::Wake(_)))
            .map(|entry| asked(&mut marks, entry.on))
            .find(|holds| *holds != LinkHolds::Nothing);
        if let Some(holds) = found {
            own.waits
                .set(SessionWaits::UNTOLD, holds == LinkHolds::Untold);
            return StepFinds::Untold;
        }
        // The bits so far, of every entry but a face's input.
        let others = marks;
        *ready = ReadyRows::none(0);
        let mut due_us = u64::MAX;
        let mut owed = false;
        let mut named = if lent.none() {
            FacesNamed::NO_ROW
        } else {
            FacesNamed::UNTOLD
        };
        for face in self.direct.walked().filter(|face| !lent.holds(face.at())) {
            if !face.words.read.marks.turned() {
                let row = face.site.facts().at_rest(face.at());
                named = named.and(row.at, row.told);
                continue;
            }
            // The count before the entry, so a link told anew meanwhile leaves another.
            let look = face.site.facts().look_row();
            named = named.and(face.at(), look.told);
            due_us = due_us.min(self.row_waits_until(face, look.established));
            owed |= Self::look_unwaited(face);
            match self.row_wait(face) {
                None => {}
                Some(FaceEntry::Holds) => owed = true,
                Some(entry) => {
                    let quiet_stack = entry.stack_left_us().is_none();
                    let FaceEntry::Wait { on, .. } = entry else {
                        return StepFinds::Untold;
                    };
                    if !quiet_stack || on.room || !on.input {
                        return StepFinds::Untold;
                    }
                    match asked(&mut marks, on.on) {
                        LinkHolds::Nothing => {}
                        LinkHolds::Something => {
                            ready.insert(face.at());
                            owed = true;
                        }
                        LinkHolds::Untold => {
                            own.waits.set(SessionWaits::UNTOLD, true);
                            return StepFinds::Untold;
                        }
                    }
                }
            }
        }
        // A row passed over is another's to turn, whose give-back no word kept here tells, and a
        // group's sends lower their row's due through a pointer to it alone (`RowWake`).
        #[cfg(feature = "group")]
        let marks = marks.filter(|_| !self.joins_groups);
        let marks = marks.filter(|_| lent.none());
        let found = self.step_found(owed, self.session_due_us(), due_us, at, marks);
        if marks.is_some() && matches!(found, StepFinds::Nothing) && named.is_told() {
            if named != own.faces {
                // The rows named other links to the last wait: one more gather names these, and the
                // looks after it ask one word.
                self.quiet.clear();
                at.left_us = None;
                return StepFinds::Untold;
            }
            own.waits.set(SessionWaits::MARKED, true);
            own.others = others.unwrap_or(u32::MAX);
        }
        found
    }

    /// What a look came to that found something `owed` a turn, or not, the session's own due read at
    /// `session_us` and the rows' earliest at `due_us`: where nothing is due yet, `at` is left how long, and the steps after it the look
    /// (`Self::quiet`), where `marks` are the bits of everything it asked.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn step_found(
        &self,
        owed: bool,
        session_us: u64,
        due_us: u64,
        at: &mut StepRead,
        marks: Option<u32>,
    ) -> StepFinds {
        let left_us = session_us.min(due_us).saturating_sub(at.now_us);
        let left_us = core::num::NonZeroU64::new(left_us).filter(|_| !owed);
        if left_us.is_none() {
            return StepFinds::Owed;
        }
        at.left_us = left_us;
        if let Some(marks) = marks {
            self.quiet.keep(due_us, marks);
        }
        StepFinds::Nothing
    }

    /// Where the walk of the pass under way stands, for a sort of a `udp/` link's input
    /// (`Self::tell_sorted_behind`): the rows below `at` passed, `at` the row it turns now.
    #[cfg(all(feature = "threads", feature = "udp-listen"))]
    #[inline(always)]
    fn walk_reaches(&self, at: usize) {
        // A row's place is below the table's bound, far below the word's.
        self.walk_at
            .store((at as u32).wrapping_add(1), Ordering::Relaxed);
    }

    /// The walk of the pass under way is over, and every row passed: what the session's turn, or a
    /// claimed face's step once the read stood up (`Self::step_lent`), sorts lands behind it,
    /// until the next wait begins (`Self::pump_wait`), from which the next walk steps what is
    /// sorted.
    #[cfg(all(feature = "threads", feature = "udp-listen"))]
    #[inline(always)]
    fn walk_over(&self) {
        self.walk_at.store(u32::MAX, Ordering::Relaxed);
    }

    /// A read of another link took input of the `udp/` link of row `at` off the socket the two
    /// share (`Self::input_wake_raw`): where the pass's walk has passed the row already, the pass is
    /// told so (`Session::sort_told`) and turns the row before it ends (`Self::turn_sorted`),
    /// rather than a pass after it waiting bounded at nothing for that input. A row still ahead of
    /// the walk is stepped by the walk itself, its input owing the step (`Self::step_owed`), and a
    /// sort between passes by the next walk: neither is told.
    #[cfg(all(feature = "threads", feature = "udp-listen"))]
    fn tell_sorted_behind(&self, at: usize) {
        let walk_at = self.walk_at.load(Ordering::Relaxed);
        if (at as u64) < u64::from(walk_at) {
            self.sort_told.leave();
            #[cfg(test)]
            if walk_at != u32::MAX {
                self.takes.sorts_behind_walk.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// The end of the sorts behind the pass's walk (`Self::end_pass`), or before a pass's wait
    /// of those behind the steps of the faces the last pass claimed (`Self::lead`): while a tell
    /// of one is left (`Self::tell_sorted_behind`), each face whose link holds input turned at the pass's reading `pass`, or one made now over the rows `ready`
    /// where none is given, its step owed by that input (`Self::step_owed`); a turn that sorts
    /// another's input behind leaves the tell again. A row `lent` to another read, or whose read
    /// slot another taker holds, is that read's to turn. One load where nothing was sorted behind.
    /// Whether a face was looked at.
    // One body for both callers: a tell is rare, and the load before it is all either pays.
    #[cfg(all(feature = "threads", feature = "udp-listen"))]
    #[inline(never)]
    fn turn_sorted(
        &self,
        #[cfg(wz_leaders)] lent: &LentSet,
        pass: Option<&QuietPass<'_>>,
        ready: &ReadyRows,
    ) -> Result<bool, SessionClosed> {
        if !self.sort_told.told() {
            return Ok(false);
        }
        let made;
        let pass = match pass {
            Some(pass) => pass,
            None => {
                let Some(reading) = self.pass_reading(false, self.due.now_us()) else {
                    return Err(SessionClosed);
                };
                made = reading.with(ready);
                &made
            }
        };
        let mut walk = RowWalk::new(
            #[cfg(feature = "group")]
            None,
        );
        while self.sort_told.take() {
            for face in self.direct.walked() {
                let marks = &face.words.read.marks;
                if marks.kind() != RowKind::Face
                    || marks.rests()
                    || !face.site.facts().read().holds_input
                {
                    continue;
                }
                #[cfg(wz_leaders)]
                if lent.holds(face.at()) {
                    continue;
                }
                #[cfg(wz_leaders)]
                let Some(mut held) = face.try_slot() else {
                    continue;
                };
                #[cfg(not(wz_leaders))]
                let mut held = face.hold_slot();
                self.row_turn(face, &mut held.0, &mut walk, pass)?;
            }
        }
        Ok(walk.looked_us.is_some())
    }

    /// The end of a read's pass (`Self::pump`), its faces turned and what they read handed
    /// out: the session's own entry served (`Self::session_turn`) where the pass's wait found a
    /// port ready or the scouting group's input, as it marked them in the reader's `own`
    /// (`Self::mark_found`), or where the session's due came by the pass's reading (`pass`), as
    /// the session's last hold left it (`SessionDue`); otherwise nothing of the session is taken.
    /// The entry is served at `read_us`, the last reading of the clock a face's look in the pass
    /// made, or else the pass's own. The calls the session's turn leaves are put in `left` for a read
    /// that leads, and made in it where there is none. `Ok(true)` where a face whose input was sorted behind
    /// the pass's walk was looked at (`Self::turn_sorted`).
    // Inlined into its one caller, the read's pass: out of line, its call cost every received
    // message about twenty-three instructions more (pc5 receive profile).
    #[cfg(any(feature = "listen", feature = "group"))]
    fn end_pass(
        &self,
        own: &mut ReaderOwn,
        read_us: Option<u64>,
        pass: &QuietPass<'_>,
        #[cfg(wz_leaders)] left: Option<&mut SeatCalls>,
    ) -> Result<bool, SessionClosed> {
        // What only the session's turn reads: a port asked for its connections, at every step
        // or where the wait found it ready, and the scouting group's input, answered.
        #[cfg(feature = "listen")]
        let found = own.waits.any(SessionWaits::ASKS_PORTS) || own.ports.row().is_some();
        #[cfg(not(feature = "listen"))]
        let found = false;
        #[cfg(feature = "scout-answer")]
        let found = found || own.waits.any(SessionWaits::SCOUTS);
        if found || self.session_came(pass.now_us) {
            self.session_turn(
                own,
                read_us.unwrap_or(pass.now_us),
                #[cfg(wz_leaders)]
                left,
            )?;
        }
        #[cfg(all(feature = "threads", feature = "udp-listen"))]
        let looked = self.turn_sorted(
            #[cfg(wz_leaders)]
            &own.lent,
            Some(pass),
            pass.ready,
        );
        #[cfg(not(all(feature = "threads", feature = "udp-listen")))]
        let looked = Ok(false);
        #[cfg(test)]
        self.takes.passes_ended.fetch_add(1, Ordering::Release);
        looked
    }

    /// Whether the session's own entry (`SessionDue`) is owed at `now_us`: its due, as the
    /// session's last hold left it, came by then.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn session_came(&self, now_us: u64) -> bool {
        self.session_due_us() <= now_us
    }

    /// When the session's own entry (`SessionDue`) is owed, on its clock in microseconds: its due as
    /// the session's last hold left it, 0 where it is owed whatever the time.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn session_due_us(&self) -> u64 {
        // A ring of the router's wake owes its turn from whichever thread rang it, with no hold
        // of the session to write the due by.
        #[cfg(feature = "router")]
        if self.router_rang() {
            return 0;
        }
        // A row owes the parts of a joined link it lost: the tell its owing left to the place it
        // waits on woke this pass, from whichever thread let that place go (`Self::pay_joined`).
        #[cfg(wz_joins_apart)]
        if self.owes_parts.load(Ordering::Acquire) {
            return 0;
        }
        // A publish dropped behind a send on one face is kept for the others from a thread that
        // found the session held (`Session::hand_off`): the end of the read's pass sends it
        // (`Self::settle_pass`), so a read that finds nothing else owed makes one.
        #[cfg(all(feature = "push", wz_one_lock))]
        if self.owed.load(Ordering::SeqCst) {
            return 0;
        }
        self.due.due_us(self.epoch_us).unwrap_or(0)
    }

    /// The session's own entry (`SessionDue`) at the end of a read's pass (`Self::end_pass`),
    /// under one take of the session's lock: the Scouts of the scouting group answered, where the
    /// reader's `own` marks that its wait found the group's input (`Self::mark_found`); then the
    /// session's bookkeeping where it is owed (`Self::serve_session`), at `now_us`, the pass's
    /// last reading of the clock. What the bookkeeping came to is carried out with the lock let go of: a lost link's tokens retracted, the
    /// connections that wait on the ports taken, first on those `own` marks found ready
    /// (`PortsFound`) and then on those asked at every step, the periodic jobs that are due run. The session's own work runs here, as its own
    /// handler, and in no face's look. `Err` where a port's refusal ended the session. Out of
    /// line: the end of every pass reaches it.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(never)]
    fn session_turn(
        &self,
        own: &mut ReaderOwn,
        now_us: u64,
        #[cfg(wz_leaders)] mut left: Option<&mut SeatCalls>,
    ) -> Result<(), SessionClosed> {
        #[cfg(test)]
        self.takes.session_turns.fetch_add(1, Ordering::Relaxed);
        let served = {
            let Some(mut held) = self.live() else {
                return Ok(());
            };
            let core = &mut held.0;
            // Read before the service settles the count. A peer's declaration moves no link, so a
            // message that declares has the next wait put nothing anew; a connection taken below
            // may, and a port let go of with it.
            if core.engine.ledger.links_moved(core.seen().moves) {
                own.links_moved();
            }
            #[cfg(feature = "scout-answer")]
            {
                core.answer_scouts(own.waits.any(SessionWaits::SCOUTS));
                own.waits.set(SessionWaits::SCOUTS, false);
            }
            self.serve_session(core, now_us)
        };
        // A read that leads makes them once it stood up (`Self::lead_read`), so the next read
        // leads while a callback runs; the one reader of a session makes them here.
        #[cfg(wz_leaders)]
        let calls = match left.as_deref_mut() {
            Some(left) => {
                *left = served.calls;
                None
            }
            None => Some(served.calls),
        };
        #[cfg(not(wz_leaders))]
        let calls = Some(served.calls);
        let jobs_due_ms = calls.and_then(|calls| self.make_seat_calls(calls));
        // Taken with no face's slot held: each connection's face is made in its row's place,
        // which is taken before the session's lock as every read of a face takes them.
        // The ports the pass's wait found ready are asked first, off the marks it left.
        #[cfg(feature = "listen")]
        let read = if served.accepts || own.ports.row().is_some() {
            own.links_moved();
            self.accept_links(
                &mut own.ports,
                #[cfg(feature = "listen-in-background")]
                now_us,
            )
        } else {
            Ok(())
        };
        #[cfg(not(feature = "listen"))]
        let read = Ok(());
        #[cfg(not(any(feature = "listen", feature = "scout-answer")))]
        let _ = own;
        // The gossip's nodes are dialled with no face's slot held, each dial's row made as a taken
        // link's is.
        #[cfg(feature = "gossip")]
        if served.gossip && read.is_ok() {
            self.carry_gossip();
        }
        // The router's tick and its offer of what it holds run with no face's slot held, as its
        // writes of a face's records' legs take each face's send place.
        #[cfg(feature = "router")]
        {
            if served.router.becomes {
                self.become_node();
            }
            self.carry_router(served.router);
        }
        if let (Some(started_ms), true) = (jobs_due_ms, read.is_ok()) {
            self.run_due_tickers(started_ms);
        }
        #[cfg(wz_leaders)]
        if let (Some(left), Err(_)) = (left, &read) {
            left.jobs_due_ms = None;
        }
        read
    }

    /// Make the calls `calls` the session's bookkeeping left, with no lock held, but the periodic
    /// jobs, whose reading is returned for the caller to run them where it runs them. Where the
    /// session's faces go to the pool's owners and this thread is the seat's, an owner makes them
    /// all (`Self::owe_calls`), so a callback that blocks holds up no accept of the seat's.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn make_seat_calls(&self, calls: SeatCalls) -> Option<u64> {
        #[cfg(wz_owners)]
        let calls = self.owe_calls(calls);
        #[cfg(feature = "liveliness")]
        if calls.lost_tokens {
            self.hand_lost_tokens();
        }
        #[cfg(not(wz_owners))]
        self.end_gets(calls.gets_ended);
        #[cfg(wz_owners)]
        if calls.gets_ended {
            self.end_left_gets();
        }
        self.tell_matching(calls.matching);
        // After the gets that ended, whose ends the machines read first.
        #[cfg(all(feature = "advanced", feature = "query"))]
        if let Some(last) = calls.get_room {
            self.tell_get_room(last);
        }
        calls.jobs_due_ms
    }

    /// Hand out the gets the bookkeeping left (`SeatGets`), taken by this thread alone.
    #[cfg(wz_owners)]
    fn end_left_gets(&self) {
        #[cfg(feature = "query")]
        {
            let left = self
                .unreleased()
                .and_then(|mut core| tables_mut(&mut core.0.app).take_left_gets());
            self.end_gets(left);
        }
    }

    /// Mark what the read's wait found, the first `found` of `own`'s rows, where the reader of each entry reads it, with
    /// nothing of the session held, as zenoh-pico's wait marks each peer it found ready on the
    /// peer itself (`_z_unicast_wait_iter_set_ready`): a face's row in the pass's set `ready`,
    /// which its step asks (`Self::step_owed`); a port's row in the reader's `own` set, and the
    /// scouting group's input as owed, both read by the session's turn after the pass
    /// (`Self::session_turn`); and a dial's answer by its face's life, looked at now
    /// (`Self::dial_answered`). What the reader's last wait marked is let go of first. A wait made
    /// on no entry marks nothing, every face read as ready (`PassReading::every`). Whether any
    /// entry found is one a reader reads: none where the wait found nothing, or the session's wake
    /// alone.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn mark_found(&self, own: &mut ReaderOwn, found: usize, ready: &mut ReadyRows) -> bool {
        *ready = ReadyRows::none(0);
        #[cfg(feature = "listen")]
        {
            own.ports = PortsFound::NONE;
        }
        #[cfg(feature = "scout-answer")]
        own.waits.set(SessionWaits::SCOUTS, false);
        let mut brings = false;
        for entry in own.room.get(..found).unwrap_or(&[]) {
            if let Some(at) = entry.face_row() {
                brings = true;
                ready.insert(at);
                if Self::DIALS_ANSWER && entry.answers_dial() {
                    self.dial_answered(at);
                }
                continue;
            }
            #[cfg(feature = "listen")]
            if let Some(row) = entry.port_row() {
                brings = true;
                #[cfg(all(test, feature = "std", feature = "threads", feature = "udp-listen"))]
                if self.takes.ports_kept_out.load(Ordering::SeqCst) {
                    continue;
                }
                own.ports.mark(row);
                continue;
            }
            brings |= entry.owes_turn;
            #[cfg(feature = "scout-answer")]
            if entry.owes_turn {
                own.waits.set(SessionWaits::SCOUTS, true);
            }
        }
        brings
    }

    /// Whether the session's dials may name their answers to a wait
    /// (`PendingDial::NAMES_ANSWER`): known when compiled, so a build whose dials never do reads
    /// no entry as one.
    const DIALS_ANSWER: bool =
        <<L as SessionLinks<LinkCount>>::Dial as wz_runtime_coop::session_drive::PendingDial<
            <L as SessionLinks<LinkCount>>::Body,
            LinkCount,
        >>::NAMES_ANSWER;

    /// Have the life of the one face looked at now where the read's wait, which found the first
    /// `found` entries of `rows`, was made on its dial's answer (`LinkWait::answers_dial`), as
    /// `dial_answered` does in a build that takes faces. The one thing a read that keeps no waits
    /// reads off what its wait found, which is every entry there (`wait_rows`): the turn reads the
    /// face as it is, and nothing else tells it of an answer before the life's own time.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    #[inline(always)]
    fn mark_dials_answered(&self, rows: &WaitRows, found: usize) {
        if Self::DIALS_ANSWER && rows.iter().take(found).any(LinkWait::answers_dial) {
            self.arm_life(self.direct.dial(), 0);
        }
    }

    /// Have the life of the face in row `at` looked at now, the read's wait having found the
    /// entry of its dial's answer (`LinkWait::answers_dial`): the life itself is owed a look by
    /// the dial's deadline alone, and a read that did not look would wait on the answer again and
    /// find it at once. Armed no later than now, beside the
    /// holder of the row's read slot, as a cause on another thread arms it. Out of line: only a
    /// build whose dials name their answers reaches it.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[cold]
    #[inline(never)]
    fn dial_answered(&self, at: usize) {
        if let Some(face) = self.direct.get(at) {
            face.words.read.due.life.lower(0);
        }
    }

    /// The session's bookkeeping under its lock `core` at `now_us`, where the ledger says it is
    /// owed (its due came, a count it follows moved, or it was owed whatever the time): the gets
    /// past their deadline ended, what the peers declared read against the matching listeners,
    /// each face that stands by for a node another face holds looked at again, the ledger settled.
    /// What the session owes once its lock is let go of (`SessionServed`).
    #[cfg(any(feature = "listen", feature = "group"))]
    fn serve_session(&self, core: &mut EngineState<L, C, Abi>, now_us: u64) -> SessionServed {
        #[cfg(wz_joins_apart)]
        if self.owes_parts.load(Ordering::Acquire) {
            self.pay_owed_parts(core, now_us);
        }
        // Before the ledger is settled, which reads when it is next due.
        #[cfg(all(feature = "advanced", feature = "query"))]
        let get_room = core.engine.get_room.take(now_us);
        let matching = self.serve_ledger(core, now_us);
        SessionServed {
            calls: SeatCalls {
                #[cfg(feature = "liveliness")]
                lost_tokens: core.faces.retracting(),
                #[cfg(not(wz_owners))]
                gets_ended: self.ended_gets(core),
                #[cfg(wz_owners)]
                gets_ended: tables_mut(&mut core.app).leave_ended_gets(),
                matching,
                #[cfg(all(feature = "advanced", feature = "query"))]
                get_room,
                jobs_due_ms: core.jobs_due_at(now_us),
            },
            // A port whose time to be listened on again came is listened on where ports are asked.
            #[cfg(feature = "listen")]
            accepts: core.engine.transport.links.ports_to_ask() || {
                #[cfg(feature = "listen-in-background")]
                let again = core.engine.transport.links.port_due_again(now_us).is_some();
                #[cfg(not(feature = "listen-in-background"))]
                let again = false;
                again
            },
            #[cfg(feature = "gossip")]
            gossip: core.engine.gossip_owes(),
            #[cfg(feature = "router")]
            router: self.router_turn(&mut core.engine.router_tick_us, now_us),
        }
    }

    /// The ledger's arm of the session's bookkeeping under its lock `core` at `now_us`, where the
    /// ledger says it is owed (its due came, a count it follows moved, or it was owed whatever the
    /// time): the gets past their deadline ended, what the peers declared read against the matching
    /// listeners, each face that stands by for a node another face holds looked at again, the
    /// ledger settled. Whether a matching listener's verdict moved. One body for the session's own
    /// entry (`Self::serve_session`) and the pass's where the dial role's face is the only face
    /// (`Self::pass_books`); each build calls it from one of them.
    #[inline(always)]
    fn serve_ledger(&self, core: &mut EngineState<L, C, Abi>, now_us: u64) -> bool {
        let mut matching = false;
        if core.engine.ledger.owes(now_us, core.seen()) {
            #[cfg(test)]
            core.engine.services.set(core.engine.services.get() + 1);
            #[cfg(all(test, any(feature = "listen", feature = "group")))]
            self.takes.served_at_us.store(now_us, Ordering::Relaxed);
            // A get the sweep timed out is handed out once the lock is let go of.
            #[cfg(feature = "query")]
            core.time_out_gets(now_us);
            // What the peers declared moved only where a face's tables were written since the
            // listeners were last read.
            let written = core.matching.written();
            if core.matching.moved(written) {
                matching = self.read_matching_in_turn(core);
            }
            #[cfg(feature = "listen")]
            self.wake_standing_by(core, now_us);
            core.settle_ledger();
        }
        matching
    }

    /// [`Self::read_matching`] for a turn. Never inlined: most turns read no verdict, and the walk
    /// inlined there costs each of them its frame and the registers it takes.
    #[inline(never)]
    fn read_matching_in_turn(&self, core: &EngineState<L, C, Abi>) -> bool {
        self.read_matching(core)
    }

    /// The pass's own entry where the dial role's face is the only face (`Self::pump`,
    /// `Self::step_lent`), made before the face's turn: the session's clock read once under its
    /// lock, the ledger's arm served (`Self::serve_ledger`) and the periodic jobs' due read; with
    /// the lock let go of, the gets it ended and the matching verdicts it moved handed out. The
    /// pass's reading, which the face's turn is made at, and when a periodic job is due by it,
    /// which the pass runs once it handed out what it read; `None` once the session closed. No
    /// look at the face's life serves the session's work: the turn looks only where an event of
    /// the life came (`Self::row_turn`).
    #[cfg(not(any(feature = "listen", feature = "group")))]
    fn pass_books(&self) -> Option<(QuietPass<'static>, Option<u64>)> {
        let mut held = self.live()?;
        let core = &mut held.0;
        let now_us = core.now_us();
        let now_ms = core.engine.session_time.ms_at(now_us);
        // Before the ledger is settled, which reads when it is next due.
        #[cfg(all(feature = "advanced", feature = "query"))]
        let get_room = core.engine.get_room.take(now_us);
        let matching = self.serve_ledger(core, now_us);
        let gets_ended = self.ended_gets(core);
        let jobs_due_ms = core.jobs_due_at(now_us);
        drop(held);
        self.end_gets(gets_ended);
        self.tell_matching(matching);
        // After the gets that ended, whose ends the machines read first.
        #[cfg(all(feature = "advanced", feature = "query"))]
        if let Some(last) = get_room {
            self.tell_get_room(last);
        }
        Some((
            QuietPass {
                now_us,
                now_ms,
                lent: PhantomData,
            },
            jobs_due_ms,
        ))
    }

    /// Have each face that stands by while another face holds the node its link reached
    /// (`LinkPhase::Held`) looked at by the next pass, at `now_us`: the session's links moved
    /// since its bookkeeping last ran, and only a look at the face reads whether the node is
    /// still held (`DirectFace::read_node`).
    #[cfg(feature = "listen")]
    fn wake_standing_by(&self, core: &EngineState<L, C, Abi>, now_us: u64) {
        for face in self.direct.walked() {
            if face.words.read.marks.kind() == RowKind::Face
                && core
                    .faces
                    .face(face.at())
                    .is_some_and(|place| matches!(place.life.phase(), LinkPhase::Held))
            {
                self.arm_life(face, now_us);
            }
        }
    }

    /// `face`'s read slot, lent for a turn of the session's one reader, who sits in the seat
    /// (`Self::pump`), counted by a test. Every taker of a read slot sits there (the read, the
    /// open, the close, a step's report), so the seat guards it and nothing is taken; a debug build
    /// fails a lend that finds it held.
    #[inline(always)]
    fn seat_slot<'f>(&self, face: &'f DirectFace<L, C, Abi>) -> SeatSlot<'f, L, C, Abi> {
        #[cfg(test)]
        self.takes.read_slot_takes.fetch_add(1, Ordering::Relaxed);
        #[cfg(wz_leaders)]
        debug_assert!(self.sole_reader, "its reads lead and follow each other");
        // SAFETY: the pump alone calls it, in the seat of a session whose every read keeps the seat
        // to its end, so no other thread reaches a slot and the seat's word orders each sitter
        // after the last. The pump lends one row's slot at a time, and what its turn of the row
        // calls takes none: a read, a close or a report made there finds the seat taken.
        unsafe { lend_guarded(&face.slot, HoldRank::ReadSlot) }
    }

    /// What a read comes to, `read` as its turns left it. A close made while the read stepped a
    /// pump (a callback's) ended the link's life but left the pump, which the read held: each goes
    /// now, once no step of it is under way, with its face's place emptied, or, where a send holds
    /// the place, emptied by that send as it lets go (`DirectFace::drop_link`): through `kept`,
    /// the slot the read holds across its wait where it holds one, and elsewhere through each
    /// row's slot, taken again under the seat, as the close lets them go (`Self::let_go_links`).
    ///
    /// Where reads lead and follow each other (`leader_seat`), another read's step may hold a
    /// face's slot with the seat free, and lets that face go itself once it let go of the slot and
    /// read the session closed: each slot is tried, and one held is passed over. The fence orders
    /// this read's last let-go before its reading of the close, as the close's fence orders its
    /// mark before its tries (`Self::let_go_link`): of a read and a close, one finds the other.
    ///
    /// A close under way (`CloseMark::closes`) still waits for the rows' links, with nothing of the
    /// session held: the rows are left to it, and one found so as the read let go of its slot is
    /// looked at again, since the close, released meanwhile, may have found that slot held. A read
    /// an executor's driver makes lets go of nothing here: its turns read the peers out with no wait
    /// (`Self::driven_close`).
    #[inline(always)]
    fn read_ends<T>(
        &self,
        kept: Option<&mut Confined<RowRead<L, C, Abi>>>,
        read: Result<T, SessionClosed>,
    ) -> Result<T, SessionClosed> {
        #[cfg(wz_reads_out_beside)]
        if wz_runtime_coop::reading_out::any() {
            wz_runtime_coop::reading_out::turn_each(None);
        }
        #[cfg(wz_leaders)]
        crate::atomic::fence(Ordering::SeqCst);
        if !self.closed.load(Ordering::Acquire) {
            return read;
        }
        #[cfg(feature = "driven-reader")]
        if self.driven_read_armed() {
            return Err(SessionClosed);
        }
        // The slot a read holds across its wait is the dial role's, the one face's: a close under way
        // finds the row once this read stood up (`Self::hand_over_close`).
        match kept.and_then(|held| Some((self.direct.get(0)?, held))) {
            Some((face, held)) => {
                self.close_row(face, &mut held.0);
            }
            None => self.let_go_links_released(),
        }
        Err(SessionClosed)
    }

    /// [`Self::let_go_links`] by a read, again where a row was left to a close under way that
    /// released the session since: that close may have found the row's slot held by this read. The
    /// fence is paired with the close's, between its release and its tries of the slots
    /// (`Self::let_go_link`).
    #[cfg_attr(feature = "threads", inline(never))]
    pub(crate) fn let_go_links_released(&self) {
        #[cfg(not(feature = "threads"))]
        self.let_go_links();
        #[cfg(feature = "threads")]
        while !self.closed.closes(Ordering::Acquire) && !self.let_go_links() {
            crate::atomic::fence(Ordering::SeqCst);
        }
    }

    /// Close the row of `face`, its read slot `slot` held by the caller in the reader's seat or
    /// the session's drop: once the close drained the session's links (`EngineHalf::released`),
    /// the face's life is looked at under the session's lock with [`LinkInput::Close`] and the
    /// I/O of a read's look (`DirectIo`), so an established link is lost by the body a read's loss
    /// runs and the record's link or dial is let go of; its place goes with it. Then whatever of
    /// the row's link is left goes (`DirectFace::let_go`): what the life let go of, a group's, or
    /// any where a step ended the session and no close drained it yet. A life closed already is
    /// told nothing more, so a row closed by a read and again by the close ends once. Out of line
    /// where the dial role's face is the only one: the close, the drop and a read's end each reach
    /// it. `false`, the row left as it is, while a close is under way that did not release the
    /// session yet: the row's link is still written by that close (`Session::drain_links`), which
    /// lets the row go after.
    #[cfg_attr(not(any(feature = "listen", feature = "group")), inline(never))]
    fn close_row(&self, face: &DirectFace<L, C, Abi>, slot: &mut RowRead<L, C, Abi>) -> bool {
        #[cfg(wz_place_waits)]
        let mut placing = None;
        #[cfg(wz_joins_apart)]
        let mut joined_to = None;
        // The close's look loses an established link as a read's does: under the places a read's
        // look holds for it (`Self::lock_parting`).
        #[cfg(all(wz_joins_apart, wz_send_lock))]
        let mut parting_send = None;
        #[cfg(wz_joins_apart)]
        let Ok(mut held) = self.lock_parting(
            face,
            &mut placing,
            &mut joined_to,
            #[cfg(wz_send_lock)]
            &mut parting_send,
            || Ok::<_, core::convert::Infallible>(self.lock_called()),
        );
        #[cfg(not(wz_joins_apart))]
        let mut held = self.lock_called();
        let core = &mut held.0;
        // Read under the lock, which the close takes between its mark and its first look at a link.
        #[cfg(feature = "threads")]
        if self.closed.closes(Ordering::Acquire) {
            return false;
        }
        if core.engine.released {
            // A close asks no dial and no handshake and ends no session: nothing to read of it.
            let _ = core.look(
                face.at(),
                LinkInput::Close,
                0,
                &mut DirectIo {
                    engine: self,
                    face,
                    slot: &mut *slot,
                    #[cfg(wz_place_waits)]
                    placing: &mut placing,
                    #[cfg(wz_joins_apart)]
                    joined_to: &mut joined_to,
                },
            );
            FacePlaces::let_go_place(&mut core.faces, face.at());
        }
        // The places go before what is left of the row's link, which their holder would leave to
        // them, and before the parts of a joined link, which go once the face's place was free.
        #[cfg(wz_joins_apart)]
        drop((placing, joined_to));
        #[cfg(all(wz_joins_apart, wz_send_lock))]
        drop(parting_send);
        // A link that joined another row's face goes once that face's send place was free after
        // it left the face, which is never waited for (`Self::pay_joined`): tried again here where
        // the row owes its parts still.
        #[cfg(wz_joins_apart)]
        if face.joined() {
            face.drop_pump(slot);
            face.forget_link(slot);
            self.pay_joined(face, core);
            return true;
        }
        face.let_go(slot, PlaceKey::under(core));
        true
    }

    /// Close each row the session made, at the close, its caller in the reader's seat
    /// (`Self::let_go_link`, `Self::read_ends`) or the session's drop: each row's slot taken
    /// again under the seat and the row closed (`Self::close_row`), a place a send holds emptied
    /// by that send as it lets go (`DirectFace::drop_link`). Where reads lead and follow each other, a row whose
    /// slot a read's step holds with the seat free is passed over: that read lets it go once its
    /// step is done (`Self::read_ends`). One body for the close and for the read a close from a
    /// callback left the links to, so both let go of the same rows; out of line where a read
    /// reaches it with no slot kept across its wait, as both callers are cold. Where every read
    /// keeps the one face's slot, the close is its one caller.
    ///
    /// The peers of the links the close ended are read to their ends in the same walk, a turn of each
    /// a round (`SessionDatagramLink::read_out_turn`), by the holder of the rows' read slots, which
    /// every read of a link is made under: a row whose peer is still to be read keeps its link for
    /// the next round, so no link's drop reads its peer out alone and the whole waits for the slowest.
    /// Once the time the close gave is over, one turn ends each.
    ///
    /// Where the program's other sessions run on this thread, one that is open may be the peer, and
    /// ends its stream only as the program steps it: the links left reading are read by the other
    /// sessions' reads from then on (`wz_runtime_coop::reading_out`), and this waits for none. The last session open
    /// waits here for every one left so.
    ///
    /// Whether no row was left to a close under way (`Self::close_row`).
    #[cfg_attr(any(feature = "listen", feature = "group", wz_leaders), inline(never))]
    pub(crate) fn let_go_links(&self) -> bool {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            use wz_runtime_coop::session_drive::{CloseClock, READ_OUT_TICK_US};
            #[cfg(wz_reads_out_beside)]
            let beside = self.reading_out.another_is_open();
            #[cfg(not(wz_reads_out_beside))]
            let beside = false;
            let mut clock = CloseClock::default();
            let whole = loop {
                let now_us = if self.closed.expired() {
                    u64::MAX
                } else {
                    clock.now_us()
                };
                let (whole, reads) = self.read_out_round(now_us, !beside);
                if !reads {
                    break whole;
                }
                #[cfg(wz_reads_out_beside)]
                if beside {
                    self.reading_out.stand(self.due.now_us());
                    break whole;
                }
                #[cfg(all(test, feature = "std"))]
                self.takes.read_out_waits.fetch_add(1, Ordering::Relaxed);
                clock.waited(READ_OUT_TICK_US);
            };
            #[cfg(wz_reads_out_beside)]
            if !beside {
                wz_runtime_coop::reading_out::wait_for_all();
            }
            whole
        }
        // The one link's drop reads its peer out.
        #[cfg(not(any(feature = "listen", feature = "group")))]
        self.close_rows(|_| false)
    }

    /// One round of `Self::let_go_links` at `now_us` since its first: whether no row was left to a
    /// close under way, and whether a link still reads its peer. With `waits` it waits a tick, on
    /// the first link that still reads: the turns of the others follow it.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(super) fn read_out_round(&self, now_us: u64, waits: bool) -> (bool, bool) {
        use wz_runtime_coop::session_drive::CloseTurn;
        let mut reads = false;
        let whole = self.close_rows(|read| {
            let still = pump_of(read).is_some_and(|pump| {
                let turn = self.read_out_turn(pump.link(), now_us);
                let still = matches!(turn, CloseTurn::Reads { .. });
                if still && waits && !reads {
                    pump.link().wait_to_read_out();
                }
                still
            });
            reads |= still;
            still
        });
        (whole, reads)
    }

    /// A turn of a session that stands closed: the time since its close is its clock's, or the waits
    /// made where that stood still for them, as a time base the program moves does (`CloseClock`).
    #[cfg(wz_reads_out_beside)]
    pub(super) fn read_out_standing(&self, waited_us: u64, waits: bool) -> bool {
        let now_us = self.due.now_us();
        let since_us = now_us.saturating_sub(self.reading_out.since_us());
        self.read_out_round(since_us.max(waited_us), waits).1
    }

    /// A turn that reads the peer of `link` out (`SessionDatagramLink::read_out_turn`), its row's
    /// read slot held by the caller. The turn writes on the link and ends it, and a session its
    /// links ended has rows a program's put or its close may be writing on beside this walk: where
    /// a link's send half keeps no hold of its own, the session's send lock, which each of those is
    /// made under, keeps the turn apart from them.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline]
    fn read_out_turn(
        &self,
        link: &impl wz_runtime_coop::session_drive::SessionDatagramLink,
        now_us: u64,
    ) -> wz_runtime_coop::session_drive::CloseTurn {
        #[cfg(all(wz_send_lock, wz_in_place))]
        let _send = self.send_held();
        link.read_out_turn(now_us)
    }

    /// Close each row whose slot is free and which `keeps` answers `false` for
    /// (`Self::let_go_links`): whether no row was left to a close under way.
    #[inline(always)]
    fn close_rows(&self, mut keeps: impl FnMut(&RowRead<L, C, Abi>) -> bool) -> bool {
        let mut whole = true;
        for face in self.direct.iter() {
            #[cfg(wz_leaders)]
            let Some(mut held) = face.try_slot() else {
                continue;
            };
            #[cfg(not(wz_leaders))]
            let mut held = face.hold_slot();
            if !keeps(&held.0) {
                whole &= self.close_row(face, &mut held.0);
            }
        }
        whole
    }

    /// Whether every face a read turns that does not rest is quiet (`Self::face_quiet`), and one
    /// at least: the read task's wait is then a quiet pass's, which a test counts.
    #[cfg(all(test, any(feature = "listen", feature = "group")))]
    fn faces_all_quiet(&self) -> bool {
        let mut any = false;
        let all = self.direct.walked().all(|face| {
            let marks = &face.words.read.marks;
            if marks.kind() != RowKind::Face || marks.rests() {
                return true;
            }
            any = true;
            Self::face_quiet(face)
        });
        all && any
    }

    /// Whether the stack under `face`'s link is due now (`LentLink::step_due_ms`): input a call
    /// over another user of its socket took off it into the stack, or a timer of the stack's own
    /// that came due. Read through a try of the face's place: a link another thread holds now is
    /// that holder's to step, and reads as not due here.
    #[cfg(all(wz_owners, feature = "quic"))]
    fn stack_due_now(&self, face: &DirectFace<L, C, Abi>) -> bool {
        self.stack_due_ms(face) == Some(0)
    }

    /// How long until the stack under `face`'s link is due (`Self::stack_due_now`), `None` for a
    /// link whose stack has no timer and holds nothing, or whose place another thread holds.
    /// Where the faces share the session's send lock the place is tried under it, as every hold of
    /// the place is made there: a send that holds the lock would find the place held by this look
    /// and write nothing. One that holds it now is a wait of a millisecond, and the link is asked
    /// again: the holder may be a send on another face, which steps this one's stack not at all.
    #[cfg(any(
        all(wz_owners, feature = "quic"),
        all(wz_send_lock, wz_runtime_link_steps)
    ))]
    fn stack_due_ms(&self, face: &DirectFace<L, C, Abi>) -> Option<u64> {
        #[cfg(wz_send_lock)]
        let Some(_send) = self.try_send_held() else {
            return Some(1);
        };
        let due = face
            .site
            .try_lend(|parts| parts.link().and_then(|link| link.step_due_ms()));
        match due {
            Lend::Lent(left_ms) => left_ms,
            Lend::Held | Lend::Empty => None,
        }
    }

    /// What `face` gives a read's wait (`wz_runtime_coop::faces::row_wait`), its stack's timer
    /// asked as `Self::stack_due_ms` asks it.
    #[inline(always)]
    fn row_wait(&self, face: &DirectFace<L, C, Abi>) -> Option<wz_runtime_coop::faces::FaceEntry> {
        #[cfg(all(wz_send_lock, wz_runtime_link_steps))]
        {
            wz_runtime_coop::faces::row_wait_by(face, face.at(), || self.stack_due_ms(face))
        }
        #[cfg(not(all(wz_send_lock, wz_runtime_link_steps)))]
        wz_runtime_coop::faces::row_wait(face, face.at())
    }

    /// [`Self::row_wait`] with the count it was read after (`wz_runtime_coop::faces::read_row`).
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn read_row(&self, face: &DirectFace<L, C, Abi>) -> wz_runtime_coop::faces::RowRead {
        #[cfg(all(wz_send_lock, wz_runtime_link_steps))]
        {
            wz_runtime_coop::faces::read_row_by(face, face.at(), || self.stack_due_ms(face))
        }
        #[cfg(not(all(wz_send_lock, wz_runtime_link_steps)))]
        wz_runtime_coop::faces::read_row(face, face.at())
    }

    /// Whether `face` is quiet: its link's session established and its life looked at at no time,
    /// so a read steps it with no look until its step tells an event or its life's entry is armed.
    #[cfg(all(test, any(feature = "listen", feature = "group")))]
    fn face_quiet(face: &DirectFace<L, C, Abi>) -> bool {
        face.words.read.due.life_us() == NEVER && face.site.facts().read().established
    }

    /// The reading of a read's pass, made once its wait is over with nothing of the session held:
    /// the session's clock at `now_us`, which every face's step in the pass is made at (`Self::row_turn`),
    /// and whether `every` face is read as ready, the wait having waited on no entry; the faces it
    /// found ready were marked as it ended (`Self::mark_found`). `None` once the session closed.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn pass_reading(&self, every: bool, now_us: u64) -> Option<PassReading> {
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        // On the epoch the links' sessions measure on, as `CoopTime::ms_at` reads it.
        Some(PassReading {
            now_us,
            now_ms: now_us.saturating_sub(self.epoch_us) / 1000,
            every,
            marked: false,
        })
    }

    /// The pump's wait (`Self::pump_wait`), and a driven read's (`Self::driven_waits`), put in
    /// `own`'s rows: the faces' entries read off their rows with nothing of the session held, then
    /// the session's own (`Timing::own_waits`) and its wake, put under one take of the session's
    /// lock and kept in the rows from one wait to the next (`SessionWaits::KEPT`), so a quiet
    /// read's wait takes nothing of the session. The faces' are kept with them while their rows tell
    /// the same (`Self::look_rows`), so a wait nothing moved before reads no entry. Bounded by what is due: the faces' by their rows,
    /// the session's as its last hold left it (`SessionDue`), read with nothing held; a due that
    /// came is no wait, and the turn at the pass's end serves it (`Self::end_pass`). For at most
    /// `most_us` microseconds, each face whose row is `lent` to another read's step passed over. A
    /// session that joins groups puts its entries at each wait, as what its groups hold moves with
    /// each datagram, and waits
    /// in a group's receive where the group's half waits there (`group-face.md`); its answer is in
    /// `awaits`, in microseconds. A port is listened on, let go of or refused only by a reader in
    /// the seat (the read's own turn, the open, the close), so no entry a wait names goes while it
    /// waits. The wait's bound (`wait_bound`, none for no wait, whatever the rows then hold), and
    /// whether such a wait, its end finding nothing, leaves nothing owed (`Self::pump_wait`): never
    /// where it ends at a due, where a link is owed a turn no entry of the wait tells
    /// (`Self::face_entries`) or waits in its own loop, where a port is asked at every step, or
    /// before the open's wait is over. `None` once the session closed.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(never)]
    fn seat_wait(
        &self,
        own: &mut ReaderOwn,
        lent: impl RowsLent,
        most_us: u64,
        #[cfg(feature = "group")] awaits: &mut Option<u64>,
        now_us: &mut u64,
    ) -> Option<(Option<u64>, Option<u64>)> {
        use wz_runtime_coop::faces::wait_bound;
        // A face the router does not read now is passed over as a lent one is.
        #[cfg(feature = "router")]
        let lent = self.gated_rows(lent);
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        // The one reading of a pass that does not wait: what is due by it, and what the pass's
        // turns are made at.
        let now_us = {
            *now_us = self.due.now_us();
            *now_us
        };
        // The entries may be put anew from here on, and name what no look asked.
        own.waits.set(SessionWaits::MARKED, false);
        // The session's entries the last wait put are kept where nothing of them moved since.
        let beside_kept = own.waits.any(SessionWaits::KEPT);
        // The faces' entries, in one walk of the rows and with nothing of the session held: a face
        // found holding input ends it, and the wait is none.
        let mut faces_due_us = u64::MAX;
        let mut owes = !self.dial_opened.load(Ordering::Relaxed);
        let put = {
            let (due_us, owes) = (&mut faces_due_us, &mut owes);
            // The rows are looked at first only where the reader may have the wait already:
            // elsewhere the one walk that puts the entries reads what the look does.
            let look = beside_kept.then(|| self.look_rows(lent, due_us, owes));
            match look {
                Some(None) => None,
                look => wz_runtime_coop::faces::gather_faces(
                    &mut own.room,
                    &mut own.faces,
                    look.flatten(),
                    move || self.face_entries(lent, due_us, owes),
                ),
            }
        };
        #[cfg(test)]
        let put = put.filter(|_| !self.takes.finds_input_held());
        let Some((faces_look, faces_stack_us)) = put else {
            #[cfg(test)]
            self.takes.held_input_reads.fetch_add(1, Ordering::Relaxed);
            return Some((None, None));
        };
        #[cfg(test)]
        {
            self.takes.pass_wait_dues.fetch_add(1, Ordering::Relaxed);
            self.takes.pass_gathers.fetch_add(1, Ordering::Relaxed);
        }
        // How long the wait may last for what is due: none where the session's due came, which the
        // session's turn after the wait serves.
        let due_us = self.due_left_us(faces_due_us, now_us);
        #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
        let left_us = due_us.min(most_us);
        let mut holds = None;
        let _waiting;
        let (session_us, ports_stack_us, session_look) = if !beside_kept {
            let held = holds.insert(self.live()?);
            // Input a group holds is read at once, so nothing is put and the clock is not read for
            // a wait that would be none.
            #[cfg(feature = "group")]
            if held.0.groups_hold_input(lent) {
                #[cfg(test)]
                self.takes.held_input_reads.fetch_add(1, Ordering::Relaxed);
                return Some((None, None));
            }
            // Marked as a holder that holds no send, so a droppable publish that finds the session
            // held for the wait tries it again at once (`LinkRooms::for_held`).
            _waiting = SendingOn::enter(&self.sending_on, Holder::Waiting);
            let core = &mut held.0;
            // A move of the links made after the due above was read, which the look after this wait
            // serves (`tests::listen_host`).
            #[cfg(test)]
            if self
                .takes
                .moves_at_waits
                .try_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                    left.checked_sub(1)
                })
                .is_ok()
            {
                core.engine.transport.links.places_mut(&mut core.faces);
            }
            // A session whose transport is its group waits in the group's receive where the group's
            // half waits there, with no wait over the rows gathered: the reactor with one handle
            // (`Timing::group_receive_most_us`). The ports are not held for it: they are waited on
            // only once a wait over the rows is gathered.
            #[cfg(all(feature = "group", not(feature = "multicast-beside-unicast")))]
            if self.joins_groups {
                if let Some(bound) = core.group_receive_most_us(most_us, lent) {
                    let us = left_us.min(bound);
                    *awaits = (us > 0).then_some(us);
                    return Some((None, None));
                }
            }
            // The ports are held, where the handshakes under way ask it, before their entries are
            // put.
            #[cfg(feature = "listen")]
            core.hold_ports_while_handshaking();
            let faces = own.room.len();
            let (session_us, ports_stack_us, beside, mut look) =
                core.own_waits(&mut own.room, lent);
            // A dial's answer is the one entry of the session's half that names a face's row and
            // waits for no input.
            let dials = Self::DIALS_ANSWER
                && own
                    .room
                    .iter()
                    .skip(faces)
                    .any(|entry| !entry.input && entry.face_row().is_some());
            // The session's wake is an entry as its ports' are, kept with them. One left out for
            // want of room bounds the wait at a look where rows are lent, whose give-back the wake
            // tells.
            let wakes = beside.is_some_and(|wake| own.room.put(wake));
            look |= beside.is_some() && !wakes && !lent.none();
            // Kept for the waits after this one where each of them would be put again as it is: no
            // group's input, no dial's answer, no port asked at each step or timed by its stack, and a wake
            // to end the wait at a change.
            // With one thread nothing moves them while the read waits, so no wake is needed;
            // a wait bounded at a look for want of one is put anew.
            #[cfg(not(feature = "threads"))]
            let wakes = wakes
                || session_us == u64::from(core.engine.config.idle_wait_ms).saturating_mul(1_000);
            let keeps = wakes && !look && ports_stack_us == u64::MAX;
            #[cfg(feature = "listen")]
            let keeps = {
                let asks = core.engine.transport.links.ports_to_ask();
                own.waits.set(SessionWaits::ASKS_PORTS, asks);
                keeps && !asks
            };
            #[cfg(feature = "group")]
            let keeps = keeps && !self.joins_groups;
            own.waits.set(SessionWaits::DIALS_NAMED, keeps && dials);
            own.waits.set(SessionWaits::KEPT, keeps && !dials);
            (session_us, ports_stack_us, look)
        } else {
            (self.due.idle_wait_us(), u64::MAX, false)
        };
        // Bounded at nothing, the wait is still made, as a look of no time: a dial's answer is read,
        // and a port asked for a connection, once a wait found it, so steps that made no wait would
        // read neither.
        // A timer a link's or a port's stack keeps of its own steps it when it falls due, as a due
        // of the rows does.
        let stack_us = faces_stack_us.min(ports_stack_us);
        // Whether the wait ends at the read's own bound, with nothing come due by then.
        let (left_us, undue) = {
            let (whole_us, due_us) = (session_us.min(most_us), due_us.min(stack_us));
            (whole_us.min(due_us), whole_us < due_us)
        };
        let bound = wait_bound(
            &mut own.room,
            lent,
            left_us,
            faces_look || session_look,
            None,
        );
        // A wait on one group's input, with the session's wake beside it or not, is made in the
        // group's receive, one system call a datagram and no turn of the session between them.
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        if let (Some(us), Some(held)) = (bound, holds.as_ref()) {
            let core = &held.0;
            if let Some(most_us) =
                super::group::awaited_alone(&mut own.room, us, core.wake_left_to_groups(), |only| {
                    groups_of(&core.faces)
                        .joins()
                        .any(|group| group.awaits(only))
                })
            {
                // With no time to wait there the receive reads one datagram, and a step of no wait
                // reads what the group holds up to its bound.
                if most_us == 0 {
                    return Some((None, None));
                }
                *awaits = Some(most_us);
            }
        }
        #[cfg(test)]
        self.count_wait(&own.room, bound);
        #[cfg(feature = "listen")]
        let owes = owes || own.waits.any(SessionWaits::ASKS_PORTS);
        let quiet = undue && !(owes || faces_look || session_look);
        Some((bound, quiet.then_some(due_us)))
    }

    /// How long from `now_us` something other than input is due: at `faces_due_us`, the earliest of
    /// the rows' dues, or at the session's own as its last hold left it (`SessionDue`), 0 where it
    /// came.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn due_left_us(&self, faces_due_us: u64, now_us: u64) -> u64 {
        self.session_due_us()
            .min(faces_due_us)
            .saturating_sub(now_us)
    }

    /// Count what a read's wait over `rows`, bounded at `bound`, names (`Self::seat_wait`).
    #[cfg(all(test, any(feature = "listen", feature = "group")))]
    fn count_wait(&self, rows: &WaitRows, bound: Option<u64>) {
        if let Some(us) = bound.filter(|_| !rows.is_empty()) {
            if us > wz_runtime_coop::session_drive::LOOK_US {
                self.takes.waits_past_look.fetch_add(1, Ordering::Relaxed);
            }
            if rows.iter().any(|entry| entry.room) {
                self.takes.room_asking_waits.fetch_add(1, Ordering::Relaxed);
            }
            if rows.iter().any(|entry| entry.port_row().is_some()) {
                self.takes.seat_port_waits.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// The session's due as its last hold left it (`SessionDue`), in microseconds from its epoch:
    /// what a test of the word reads (`tests::listen_host`, `std`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn quiet_due_word(&self) -> u64 {
        self.due.due_word_us()
    }

    /// Owe the session's bookkeeping at its next look (`Ledger::owe`), under one hold: what a test
    /// of the word moves (`tests::listen_host`, `std`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn owe_bookkeeping(&self) {
        self.lock().0.engine.ledger.owe();
    }

    /// The turn of a group's row `face` in the read's walk (`Self::row_turn`), `slot` its read
    /// slot, at the pass's reading `now_us`, as a face's row is turned: its group's step
    /// (`Self::group_step`), then a look at its life (`Self::look`) where the step or a program's
    /// answer brings it something (`group::GroupPump::brings`), its time came, or the session
    /// closed, so a turn that brings nothing takes the session for its step alone. A look that
    /// opened a join has the row turned again at once, whose step sends the join's first JOIN, so
    /// a join the stack answers as it is asked is up in the turn that asked it. Every read that
    /// turns the row, the walk's, the open's first (`Self::settle_groups`), an owner's
    /// (`Self::own_pass`) and the seat's, turns it whole. Where the seat's walk turns the row
    /// (`RowWalk::gives`), it is given to a thread of the read team where it may go
    /// (`Self::gives_group`), before a step reads what the group sent, so the seat hands out none
    /// of it. A turn that finds the session closed, or ends it, leaves the group whose row it
    /// holds and fails.
    #[cfg(feature = "group")]
    #[inline(never)]
    fn group_turn(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        walk: &mut RowWalk,
        mut now_us: u64,
    ) -> Result<(), SessionClosed> {
        #[cfg(test)]
        self.takes.group_row_turns.fetch_add(1, Ordering::Relaxed);
        loop {
            #[cfg(wz_owners)]
            if walk.gives && self.gives_group(face, slot) {
                walk.gave = true;
                return Ok(());
            }
            self.group_step(face, slot, walk, now_us);
            let looks = now_us >= face.words.read.due.life_us()
                || slot.rx().group().is_some_and(|pump| pump.brings())
                || self.closed.load(Ordering::Acquire);
            if !looks {
                break;
            }
            if let Err(closed) = self.look(face, slot, walk) {
                self.leave_group_row(face, slot);
                return Err(closed);
            }
            now_us = walk.looked_us.unwrap_or(now_us);
            if !slot.rx().group().is_some_and(|pump| pump.opened()) {
                break;
            }
        }
        walk.looked_us = Some(now_us);
        Ok(())
    }

    /// What a look at the life of the group's row `face` brings it, `slot` the row's read slot, as
    /// `DirectFace::next_input` reads a link's: the open, where the life was not opened yet; what
    /// the join's session came to since the last look (`group::GroupPump::told`); or a program's
    /// answer of the join it was asked for.
    #[cfg(feature = "group")]
    fn group_input(
        &self,
        face: &DirectFace<L, C, Abi>,
        core: &mut EngineState<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        #[cfg(wz_place_waits)] placing: Option<&mut DirectPlacing<'_, L, C, Abi>>,
    ) -> LinkInput {
        // Read by a program's answer alone.
        #[cfg(all(wz_place_waits, not(feature = "app-transport")))]
        let _ = placing;
        use super::group::Came;
        let at = face.at();
        if core
            .faces
            .get(at)
            .is_some_and(|place| place.life.phase() == LinkPhase::Idle)
        {
            return LinkInput::Open;
        }
        let Some(pump) = slot.rx_mut().pump_mut() else {
            return LinkInput::Tick;
        };
        match pump.told() {
            Came::Up => LinkInput::Established,
            Came::Ended => {
                end_join_retry(core, at);
                LinkInput::Ended
            }
            Came::Opened => LinkInput::Tick,
            #[cfg(feature = "app-transport")]
            Came::Nothing => join_answered(
                core,
                face,
                slot,
                #[cfg(wz_place_waits)]
                placing,
            ),
            #[cfg(not(feature = "app-transport"))]
            Came::Nothing => LinkInput::Tick,
        }
    }

    /// What a look at the life of the group's row `face`, `slot` its read slot, leaves of it under
    /// the session's lock (`state`). A life at rest has the dial role's face judged
    /// again on what the session still holds (`LinkPlan::rest_dial`), and whether a group is
    /// joined is kept where the session's transport is read with no take of its lock
    /// (`Session::has_transport`).
    #[cfg(feature = "group")]
    fn group_looked(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &RowRead<L, C, Abi>,
        state: &mut EngineState<L, C, Abi>,
    ) {
        let rested = state
            .faces
            .get(face.at())
            .is_some_and(|place| place.life.phase() == LinkPhase::Closed);
        if rested {
            state.rest_dial();
        }
        self.groups_joined
            .store(groups_up(&state.faces) != 0, Ordering::Release);
        // A row whose pump holds a session is armed by the tail of its step's walk
        // (`Self::group_step`), as a link's is, never by a look: an arm lowers the timers' bound
        // for good until a walk settles it, so a look's due of the step about to be made would end
        // the next wait at once. One that holds none is stepped by nothing.
        if !slot.rx().group().is_some_and(|pump| pump.holds_session()) {
            self.arm_pump(face, u64::MAX);
        }
    }

    /// What a look at the life of the group's row `face`, `slot` its read slot, tells once the
    /// session's lock is let go of: the engine's router the link of the join it opened, before the
    /// join's first step reads what a member sends, and the group's members, where the look found
    /// it `up`, what a new link is asked (`Groups::ask_group`), under the row's send place and the
    /// session's lock, as a send on the row takes them. Out of line where the engine's threads
    /// read, as `Self::look_life` is: a link's look, which tells no group, holds none of its frame.
    #[cfg(feature = "group")]
    #[cfg_attr(feature = "threads", inline(never))]
    fn tell_group(&self, face: &DirectFace<L, C, Abi>, slot: &RowRead<L, C, Abi>, up: bool) {
        #[cfg(all(feature = "router", feature = "access-acl-multicast"))]
        if slot.rx().group().is_some_and(|pump| pump.opened()) {
            self.tell_group_links();
        }
        #[cfg(not(all(feature = "router", feature = "access-acl-multicast")))]
        let _ = slot;
        if !up {
            return;
        }
        let mut turn = self.place_turn();
        let (key, mut session) = turn.split();
        lend_group(
            face,
            super::group::PlaceTake::Hold,
            key,
            super::group::LendTx::new(&mut |tx| {
                if let Some(mut held) = session.live() {
                    held.0.ask_group(face.at(), tx);
                }
            }),
        );
    }

    /// The step of a group's row `face` in its turn (`Self::group_turn`), `slot` the row's read
    /// slot, at `now_us`, as a face's pump is stepped: none is made where the row holds no running
    /// session. What the step came to, the session up or ended at it, is left in the row's pump
    /// for the look after it (`group::GroupPump::told`), as a link's pump leaves its end in the
    /// read slot.
    ///
    /// Each record a step reads is dispatched under the session's lock, which is let go of before
    /// it is handed out (`DirectSink`), as a face's are, with the row's slot held, so a callback's
    /// read finds it held and reads nothing. A step reads the datagrams of the group's socket up to
    /// `GROUP_READS_PER_MOVE` of them (the bound the row's pump holds, `GroupPump::most`), each
    /// datagram's records handed out before the next is received, so a burst is read by one step
    /// of one read, its fixed part (the stop, the carrier, the beacon, the writes) taken once. What
    /// a burst holds past a callback that closed the session is read and taken by nothing, a
    /// closed session's state being reached by no record. The first group whose receive waits
    /// takes `awaited_us`, the time the read made no wait for: it is read in its receive by one step
    /// whose reads are a run of waits there, a datagram after each, with nothing of the session
    /// held while it waits, until that time is out or the read owes the session a turn
    /// (`wz_session_core::group_step::GroupStep::waits_until`).
    #[cfg(feature = "group")]
    #[inline(never)]
    fn group_step(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        walk: &mut RowWalk,
        now_us: u64,
    ) {
        let Some(pump) = slot.rx().group().filter(|pump| pump.holds_session()) else {
            return;
        };
        // A burst read to its bound leaves the group's mark of input for the next read's
        // wait, so that read does not wait for what the socket already holds. A read that does
        // not wait in the group's receive steps it by the run of no wait, the one loop of both. A
        // run that waits reads one datagram after each wait: the next is waited for in the
        // receive, where the step's own receive would find none and cost a system call that
        // answers nothing.
        let (most, deadline_us) = match walk.awaited_us {
            Some(timeout_us) if pump.awaits_input() => {
                walk.awaited_us = None;
                // A receive that waits may take the group's input out of a wait over the
                // session's links, which a read that makes such a wait puts back first.
                self.groups_rest_owed.store(true, Ordering::Release);
                (
                    core::num::NonZeroUsize::MIN,
                    now_us.saturating_add(timeout_us),
                )
            }
            _ => (pump.most(), now_us),
        };
        walk.took
            .and(self.step_group(face, slot, most, now_us, deadline_us));
        // The rest of an answer a member is owed is gone on with before the slot is let go of,
        // after the step, which sent any JOIN its refusal asked for; then each Final left in its
        // query's row, the group's among them.
        if let Some(pump) = slot.rx().group() {
            self.answer_owed(&pump.notes());
        }
        #[cfg(wz_owes_answers)]
        self.send_answers_owed();
        // The walk's tail arms the row's pump with what the step and the answer after it left, as
        // a link's walk arms its pump (`Self::walk`).
        if let Some(pump) = slot.rx().group() {
            self.arm_pump(face, pump.due_us());
        }
    }

    /// Go on with the rest of the answer a member of the group is owed, once `notes` say one is
    /// (`group::GroupNotes::answer_owed`): under the row's place, waited for, and the session's
    /// lock, as a send on the row takes them (`PlaceTurn`), with the read's slot held and nothing
    /// else. An answer refused while another thread held the place goes on once that thread lets go.
    #[cfg(feature = "group")]
    fn answer_owed(&self, notes: &super::group::GroupNotes<SinkOf<L>, C, GroupOf<L>, Abi>) {
        if !notes.owes_answer() {
            return;
        }
        let mut turn = self.place_turn();
        let (key, mut session) = turn.split();
        notes.hold_row(
            key,
            super::group::LendTx::new(&mut |tx| {
                if let Some(held) = session.live() {
                    let _ = notes.answer_owed(tx, super::tables(&held.0.app));
                }
            }),
        );
    }

    /// Leave the group whose session `face`'s row holds, `slot` its read slot, which the caller
    /// holds: a step of the row whose stop is asked, the walk every step of the row is
    /// (`Self::step_group`), whose begin tells the group it leaves, and the group let go of after
    /// it. A stop owes its own sends (a batch window's open frames, then the Close), so the step
    /// waits for the row's send place before the session's lock, as every send on the row takes
    /// them, and they leave behind whatever another holder sends there. Out of line: a turn that
    /// finds the session closed before its step and one that finds it closed after, and the
    /// close's walk of the rows, leave through this one body.
    #[cfg(feature = "group")]
    #[inline(never)]
    fn leave_group_row(&self, face: &DirectFace<L, C, Abi>, slot: &mut RowRead<L, C, Abi>) {
        #[cfg(test)]
        self.takes.group_leave_waits.fetch_add(1, Ordering::Relaxed);
        let stopped = slot.rx().group().map(super::group::GroupPump::ask_stop);
        if let Some(now_us) = stopped {
            let _ = self.step_group(face, slot, core::num::NonZeroUsize::MIN, now_us, now_us);
        }
        let_group_go(slot);
    }

    /// Leave each group whose session a row holds at the session's close, before it takes the
    /// session's lock: each row's slot taken in the reader's seat, and the row left as its read
    /// would leave it (`Self::leave_group_row`). Where a reader sits in the seat, that read leaves
    /// the rows, finding the session closed after its step (`Session::look`). A session a step
    /// closed and let go of already (`EngineHalf::released`) has no group to leave.
    #[cfg(feature = "group")]
    pub(super) fn leave_group_rows(&self) {
        let Some(_seat) = self.seat.sit(self) else {
            return;
        };
        for (_, face) in self.direct.group_rows() {
            let mut slot = face.hold_slot();
            if self.lock().0.engine.released {
                return;
            }
            self.leave_group_row(face, &mut slot.0);
        }
    }

    /// Let go of each group a row holds still, at the engine's drop: one whose close found the
    /// reader's seat taken, and whose read ended before it left the row. Its row in the state's
    /// table of groups would let its transport go with the state, but only after the rows, one of
    /// which lent the group's session the word it writes its due in: the word is taken back here,
    /// while the row stands.
    #[cfg(feature = "group")]
    pub(super) fn let_groups_go(&mut self) {
        for face in self.direct.made_mut() {
            // Owned whole, the face's slot is free: the take finds no holder, and lends the slot's
            // holder the row whose words it writes.
            let face = &*face;
            let_group_go(&mut face.hold_slot().0);
        }
    }

    /// Whether no row holds a group, asked as the rows are dropped.
    #[cfg(feature = "group")]
    pub(super) fn holds_no_group(&mut self) -> bool {
        self.direct.made_mut().all(|face| {
            let face = &*face;
            face.hold_slot().0.rx().group().is_none()
        })
    }

    /// What the send part of a join placed in the group row `row`'s send place holds of the row
    /// (`RowWake`): the row's pump entry and the session's reader's wake. The entry lies in the
    /// row, which stays where it lies until the engine's drop.
    #[cfg(feature = "group")]
    fn row_wake(&self, row: &DirectFace<L, C, Abi>) -> RowWake {
        RowWake {
            entry: NonNull::from(&row.words.read.due.pump),
            #[cfg(feature = "threads")]
            reader: NonNull::from(&self.reader_wake),
            #[cfg(wz_tx_coalesce)]
            waiting: NonNull::from(&self.readers_waiting),
        }
    }

    /// `send` on the send part of each group the session joined, through the group's row's send
    /// place, the one reach of the group's transmit state, waited for with the session's lock not
    /// taken, for a group whose link is open (its first JOIN left, its session not ended): a step of
    /// the batch window (`Self::batch_all`) and a JOIN sent now (`Self::send_join_on_groups`). How
    /// many groups it reached.
    #[cfg(feature = "group")]
    pub(super) fn on_group_rows(&self, send: &mut dyn FnMut(&GroupTxOf<L, C>)) -> usize {
        if !self.joins_groups {
            return 0;
        }
        let mut reached = 0usize;
        for (_, row) in self.direct.group_rows() {
            if self.closed.load(Ordering::Acquire) {
                break;
            }
            #[cfg(test)]
            self.takes.group_join_waits.fetch_add(1, Ordering::Relaxed);
            let turn = self.place_turn();
            // A row whose place holds no send part is a group no join was seated in yet.
            let Some(mut place) = row.group_place(turn.key()) else {
                continue;
            };
            #[cfg(test)]
            self.takes.group_places_held.fetch_add(1, Ordering::Relaxed);
            let Some(tx) = place.tx().filter(|tx| tx.is_live()) else {
                continue;
            };
            send(tx);
            reached = reached.saturating_add(1);
        }
        reached
    }

    /// One step of the group's session in `face`'s row, `slot` its read slot, which the read
    /// holds, reading up to `most` datagrams at `now_us`, its members' chains staged in the Router
    /// of the group's face (`reassembly-router`, its policy on), or else in the members' own
    /// buffers in the group's row: what it reads handed out as it is read, and the drains its
    /// Pushes put off made after it. Its reads are a run up to `deadline_us`: of waits in the
    /// group's receive, `most` datagrams after each, or, at `now_us`, of no wait
    /// (`wz_session_core::group_step::GroupStep::waits_until`). The step is one walk of the
    /// group's own reads, made once for it (`group::GroupPump::walk`), as a link's walk walks its
    /// receive, into the hand of the group's records (`DirectSink::group`); whether the session
    /// ended at it is left in the row's pump for the look after it (`group::GroupPump::told`).
    /// What its reads came to (`Took`).
    ///
    /// The step's own sends (its beacon, the group's keep-alive, what the socket refused) leave
    /// through the group's row's send place: at the session's due the place is held, waited for
    /// before the session's lock as every send on the row takes them, handed to the walk's reads
    /// and let go of once those sends are made, before any record is handed out (`GroupHost::sent`). A
    /// step before the due waits for nothing: it tries the place, once for all it sends, and one
    /// another holder has leaves its frames to that holder's sends and its beacon to a step at the
    /// due.
    #[cfg(feature = "group")]
    fn step_group(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        most: core::num::NonZeroUsize,
        now_us: u64,
        deadline_us: u64,
    ) -> Took {
        let (rx, beside) = slot.parts_mut();
        #[cfg(feature = "reassembly-router")]
        let LinkRx {
            held,
            grouped,
            router,
            ..
        } = rx;
        #[cfg(not(feature = "reassembly-router"))]
        let LinkRx { held, grouped, .. } = rx;
        let Some(pump) = LinkRx::group_mut(held, *grouped) else {
            return Took::of_step(0, || false);
        };
        let RowRecords::Group(records) = beside else {
            return Took::of_step(0, || false);
        };
        // A group's session is of one thread's types, which it shares with the group's face in
        // the session's state (the stage, the link, the members' rows, the end): with other
        // threads (`threads`) it is stepped with the session's lock held, as every reach of
        // that face is, so they are reached by one thread at a time (`UnderCoreLock`). The
        // lock is let go of for a record the step read, whose dispatch takes it over
        // (`DirectSink`) and calls its callbacks with it let go of, and for a wait in the group's
        // receive, and taken again where the step next reaches them (`EventSink::hold`). With no
        // other thread nothing else reaches them meanwhile, and nothing is held.
        // The walk's hand holds the lock from here, and lets it go once the step is made, before
        // the drains its Pushes put off, which take it themselves (`DirectSink::group_walked`).
        // A step that owes only the frame a message left open (`group::GroupTx::push`) tries the
        // place, as a step before the due does: a droppable put that meets its hold waits for it
        // (`Self::group_leg`), and a try that meets a sender's hold leaves the frame owed, the
        // group due again within its tick (`group::GroupPump::due_us`).
        let owes = pump.owes_sends(now_us);
        #[cfg(test)]
        if owes {
            self.takes.group_step_waits.fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(not(wz_one_lock))]
        let held = owes.then(|| self.group_row_place(face)).flatten();
        #[cfg(feature = "threads")]
        let core = self.lock();
        // SAFETY: in the one-lock form the session's lock is held from here until the first
        // record the step read is handed out or the first wait in the group's receive, and the
        // step lets go of the hold taken with this key before either: its own sends are made, and
        // the hold of the place let go of, as its walk begins (`GroupHost::sent`); a begin that
        // finds the session ended reads nothing after it.
        let key = unsafe { PlaceKey::held() };
        #[cfg(wz_one_lock)]
        let held = owes.then(|| face.group_place(key)).flatten();
        let held = if owes {
            held
        } else {
            face.try_group_place(key)
        };
        let Some(now_ms) = pump.walk_begins(
            #[cfg(feature = "reassembly-router")]
            router.as_mut(),
            most,
            now_us,
            deadline_us,
        ) else {
            pump.note_step(true);
            return Took::of_step(0, || false);
        };
        // SAFETY: the sink hands what is left whenever it is asked (`DirectSink::hand_asked`), and
        // the row's read slot, held for the step, keeps its room from every other walk.
        #[cfg(feature = "queryable")]
        let mut asked = unsafe { AskPlace::under_walk(face.body.ask_room()) };
        let mut hand = DirectSink::group(
            self,
            #[cfg(any(wz_owes_answers, feature = "interest-answer", wz_place_waits))]
            face,
            records,
            #[cfg(feature = "query")]
            now_us,
            #[cfg(feature = "queryable")]
            &mut asked,
            #[cfg(feature = "threads")]
            Some(core),
        );
        let units = pump
            .walk(
                #[cfg(feature = "reassembly-router")]
                router.as_mut(),
                held,
                now_ms,
                &mut hand,
            )
            .unwrap_or(0);
        // What the step's end writes of the session (its end, the members' chains, the mark of
        // input) is written under the session's lock, which the hand holds again for it.
        hand.hold();
        pump.walk_ends(
            #[cfg(feature = "reassembly-router")]
            router.as_mut(),
        );
        hand.group_walked();
        #[cfg(test)]
        self.takes
            .group_walk_units
            .fetch_add(units, Ordering::Relaxed);
        // A library whose program steps its reads is told what each read took
        // (`Session::read_took`). A group's walk that read none tells no flow: a single read
        // answers by the flow of a face's link alone.
        Took::of_step(units, || false)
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
            #[cfg(wz_leaders)]
            let Some(mut held) = row.try_slot() else {
                self.groups_rest_owed.store(true, Ordering::Release);
                continue;
            };
            #[cfg(not(wz_leaders))]
            let mut held = row.hold_slot();
            #[cfg(test)]
            self.takes
                .group_inputs_rested
                .fetch_add(1, Ordering::Relaxed);
            let rx = held.0.rx_mut();
            if let Some(pump) = LinkRx::group_mut(&mut rx.held, rx.grouped) {
                pump.rest_input_wait();
            }
        }
    }

    /// Whether the read owes the session a turn of its own at `now_us`: its bookkeeping
    /// (`Ledger::owes`, what a face's turn looks at first) or a periodic job due. A closed
    /// session is owed the read's end.
    ///
    /// Where a read task reads beside the program's calls, it is read off the session's due word
    /// with nothing held, which the step that read the datagram wrote as it let the session go, and which a hold of any
    /// other thread since wrote again (`SessionDue`): a read waiting in a group's receive so asks
    /// once a datagram with no take of the session's lock, as zenoh-pico's read task handles a
    /// datagram with no look at its session's timers, and the word owes a turn wherever the
    /// bookkeeping or a periodic job does.
    #[cfg(feature = "group")]
    fn read_owed(&self, now_us: u64) -> bool {
        #[cfg(feature = "threads")]
        {
            self.closed.load(Ordering::Acquire)
                || self
                    .due
                    .due_us(self.epoch_us)
                    .is_none_or(|due_us| now_us >= due_us)
        }
        #[cfg(not(feature = "threads"))]
        {
            let Some(held) = self.live() else {
                return true;
            };
            held.0.engine.ledger.owes(now_us, held.0.seen()) || held.0.jobs_due_at(now_us).is_some()
        }
    }

    /// Whether a read waiting in a group's receive owes the session a turn at `now_us`
    /// (`Self::read_owed`): what the group's tests ask, so built where they are (`tests::group`).
    #[cfg(all(
        test,
        feature = "std",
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
        feature = "group",
        feature = "app-transport",
        feature = "threads"
    ))]
    pub(crate) fn owe_group_inputs(&self) {
        self.groups_rest_owed.store(true, Ordering::Release);
    }

    /// Make the face of each group the config lists, at the open, which sits in the session's
    /// seat, so no read holds a row's slot: the group's row of the reads made at its place
    /// (`Self::make_row`), its endpoint read into the plan its joins are opened from, one that
    /// names no group judged as the open judges a port it could not listen on
    /// (`Groups::group_judged`), and its life made due at once, whose first look joins it
    /// (`Self::settle_groups`). Every group's face is made before any joins,
    /// so a group whose join is refused is judged with the groups after it held.
    /// [`OpenError::Group`] for the first group whose judgment ends the open.
    #[cfg(feature = "group")]
    fn make_groups(&self) -> Result<(), OpenError> {
        #[cfg(feature = "interceptors")]
        {
            let core = self.lock_called();
            if let Some(notice) =
                crate::engine::group_policy_notice(&core.0.engine.config, &core.0.engine.policy)
            {
                wz_session_core::diag_warn!("{notice}");
            }
        }
        let count = self.lock_called().0.group_count();
        for at in 0..count {
            let at_place = {
                let core = self.lock_called();
                let at_place = core.0.group_place_of(at)?;
                // The group's row of the reads is made before its place takes the group's record.
                if !self.make_row(&core.0, at_place) {
                    return Err(heap_refused(core::mem::size_of::<DirectFace<L, C, Abi>>()).into());
                }
                at_place
            };
            let Some(face) = self.direct.get(at_place) else {
                return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
            };
            let held = face.hold_slot();
            let mut locked = self.lock_called();
            let core = &mut locked.0;
            if let Some(Err(why)) = groups_of(&core.faces).join(at).map(|join| &join.endpoint) {
                // A group passed over has no face.
                let refused = EndpointRefusal::new(EndpointAt::Group(at), *why);
                core.group_judged(at, OpenError::Group(refused))?;
                continue;
            }
            core.make_group_face(at, at_place)?;
            let Some(group) = groups_of(&core.faces).slot(at) else {
                return Err(OpenError::NoTask(SpawnRefusal::NoTaskCell));
            };
            // SAFETY: the row stays where it lies until the engine's drop (`DirectFace::init_at`); a
            // send is made through the place only while the engine stands, and none once its drop
            // lets the rows go.
            let stands = unsafe { NonNull::from(face).as_ref() };
            group.seat_row(group_send_place(stands));
            // The row is the group's from here on, which its read walks to.
            self.direct.hold_group(at_place);
            self.arm_life(face, 0);
            // The group's row goes to the tasks of the path its endpoint belongs to, as a link's
            // does. The endpoint is read from the group's plan, the session's one copy of its
            // text.
            #[cfg(feature = "link-tasks")]
            self.paths.place(
                at_place,
                groups_of(&core.faces)
                    .plan(at)
                    .map(|plan| plan.locator().endpoint()),
            );
            drop(locked);
            drop(held);
        }
        Ok(())
    }

    /// The earliest due of the rows, read off each row with nothing of the
    /// session held, 0 where a row's link holds input its read took: the dues of its entries and its link's due word, the word read anew first
    /// where its link left it so (`DirectFace::read_word`), in the reader's seat, as a row's read
    /// slot is the seated reader's: a reader that sits there meanwhile reads it itself, and the row
    /// is due at once until it did. What a program asks between reads; a
    /// read's wait reads them in its one look at the rows (`Self::look_rows`). No
    /// bound over them is kept, so no write of a due reaches past its row.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(never)]
    fn rows_due_us(&self) -> u64 {
        #[cfg(test)]
        self.takes.dues_walked.fetch_add(1, Ordering::Relaxed);
        let mut due_us = NEVER;
        for face in self.direct.walked() {
            // A row that rests has no due, and whoever wakes it has it due after.
            if !face.words.read.marks.turned() {
                continue;
            }
            if face.site.facts().read().holds_input {
                return 0;
            }
            if face.word_is_stale() {
                if let Some(_seat) = self.seat.sit(self) {
                    face.read_word();
                }
                #[cfg(feature = "threads")]
                self.hand_over_close();
            }
            due_us = due_us.min(self.row_due_us(face));
        }
        due_us
    }

    /// A read's turn of the row `face`, its read slot held as `slot`: its pump stepped, and its
    /// life looked at where something is to be told to it. The one turn of every row, out of line, whether
    /// the table holds one face or many. Where faces may be many (`listen` or `group`) the pump is
    /// stepped at the pass's reading (`pass`), made with nothing of the session held, where the
    /// step is owed (`Self::step_owed`, every face where the read keeps no waits), and the life is
    /// looked at after the step, and only where the step told it an event (the pump ended, the
    /// link's session moved: `Self::walk`), its own entry came by the reading, its link's end is
    /// over, or the open still waits for the dial role: a face the step told nothing and whose life
    /// is not due is served with no take of the session. One turn in every form: where the dial
    /// role's face is the only face, the pass's own entry made the reading and served the
    /// session's bookkeeping before the turn (`Self::pass_books`). What the turn came to is left in `walk`; `Err` where the session
    /// closed or a look ended it.
    ///
    /// A group's row is turned by its own turn (`Self::group_turn`).
    ///
    /// Where the engine's threads read, the step is the body out of line (`Self::row_step`) and the
    /// look is made once it returned, so what a step reads by is not held under the calls a look
    /// makes, the deepest of a read.
    #[cfg_attr(feature = "threads", inline(always))]
    #[cfg_attr(not(feature = "threads"), inline(never))]
    fn row_turn(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        walk: &mut RowWalk,
        pass: &QuietPass<'_>,
    ) -> Result<(), SessionClosed> {
        if self.row_step(face, slot, walk, pass)? {
            cold_path();
            self.look(
                face,
                slot,
                #[cfg(any(feature = "listen", feature = "group"))]
                walk,
            )?;
        }
        Ok(())
    }

    /// The step of the row `face` in its turn (`Self::row_turn`): whether the turn owes its life a
    /// look.
    #[cfg_attr(feature = "threads", inline(never))]
    #[cfg_attr(not(feature = "threads"), inline(always))]
    fn row_step(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        walk: &mut RowWalk,
        pass: &QuietPass<'_>,
    ) -> Result<bool, SessionClosed> {
        #[cfg(feature = "group")]
        if face.words.read.marks.kind() == RowKind::Group {
            cold_path();
            self.group_turn(face, slot, walk, pass.now_us)?;
            return Ok(false);
        }
        // Judged once for the turn: whether the step is owed, and whether it serves what came.
        #[cfg(any(feature = "listen", feature = "group"))]
        let (due, owed) = if pass.marked {
            (false, true)
        } else {
            cold_path();
            let read = face.site.facts().read();
            let due = self.step_due(face, pass);
            (due, self.step_owed(face, pass, read, due))
        };
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let (due, owed) = (self.step_due(face, pass), true);
        // A step that ended the pump or moved the link's session is told the life at once, in the
        // read that made it, as zenoh-pico's read task closes the transport on the read that failed:
        // the walk answers so, off the word it read last, and a row that is not stepped is asked it.
        let moved = if owed {
            self.walk(face, slot, pass, due, &mut walk.took)
        } else {
            Self::look_unwaited(face)
        };
        // Each face is looked at in every pass until the open's wait for the dial role is over,
        // whatever the clock reads: a dial under way is asked at a look, paced on the session's
        // clock, and a clock the program moves does not move while the program waits in its open,
        // so a pass that looked only at the life's time would ask it never again. Read last and
        // relaxed: a pass that reads the wait as still on looks once more, and the life's time
        // decides every pass after the open.
        let looks = moved
            || pass.now_us >= face.words.read.due.life_us()
            || !self.dial_opened.load(Ordering::Relaxed);
        #[cfg(test)]
        {
            let takes = &self.takes;
            let count = match (looks, moved) {
                (true, true) => &takes.walk_looks,
                (true, false) => &takes.face_turns,
                (false, _) => &takes.quiet_steps,
            };
            count.fetch_add(1, Ordering::Relaxed);
        }
        Ok(looks)
    }

    /// Until when the row `face`, whose step owed its life no look, rests on its link's input alone:
    /// the earliest of its life's due, its pump's and its link's; 0, an instant that came,
    /// where it does not rest: its link owes a step or is waited on for more, does not stand
    /// established, or is held back by the router, which lets it go from any thread. A due to be read
    /// anew is an instant that came as well: reading it is a look, which the next step makes.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn rests_until(&self, face: &DirectFace<L, C, Abi>) -> u64 {
        let rests = face.site.facts().stands_at_rest();
        #[cfg(feature = "router")]
        let rests = rests && !face.words.gated.load(Ordering::Acquire);
        if !rests {
            cold_path();
            return 0;
        }
        let link_ms = wz_session_core::due_word::wait_due_ms(&face.words.due_word.0);
        let own_us = face.words.read.due.earliest_us();
        own_us.min(self.epoch_us.saturating_add(link_ms.saturating_mul(1000)))
    }

    /// The entry a thread of the read team holds the group's row `face` by, read under its slot
    /// `slot` (`GroupPump::input_on`): `None` where the row may not go to one. A row the engine's
    /// router holds back stays with the seat, as a face's does (`Self::ownable`).
    #[cfg(all(wz_owners, feature = "group"))]
    fn group_entry(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &RowRead<L, C, Abi>,
    ) -> Option<wz_runtime_coop::session_drive::WaitOn> {
        if face.words.read.marks.kind() != RowKind::Group {
            return None;
        }
        #[cfg(test)]
        if self.takes.groups_kept.load(Ordering::Acquire) {
            return None;
        }
        #[cfg(feature = "router")]
        if face.words.gated.load(Ordering::Acquire) {
            return None;
        }
        slot.rx()
            .group()
            .and_then(super::group::GroupPump::input_on)
    }

    /// Give the group's row `face`, whose read slot the read in the seat holds as `slot`, to a
    /// thread of the read team (`Self::give_owner`) where it has an entry to be held by
    /// (`Self::group_entry`). Where a read waited in a group's receive since the inputs were last
    /// named, the row's input is named to a wait again first, as the read's next wait names it
    /// (`Self::rest_groups_on_their_input`): an owner waits on its set, never in the receive.
    #[cfg(all(wz_owners, feature = "group"))]
    fn gives_group(&self, face: &DirectFace<L, C, Abi>, slot: &mut RowRead<L, C, Abi>) -> bool {
        let Some(on) = self.group_entry(face, slot) else {
            return false;
        };
        if self.groups_rest_owed.load(Ordering::Acquire) {
            let rx = slot.rx_mut();
            if let Some(pump) = LinkRx::group_mut(&mut rx.held, rx.grouped) {
                pump.rest_input_wait();
            }
        }
        self.give_owner(face.at(), on)
    }

    /// Whether `face`'s own time came by `pass`'s reading, its read slot held: its pump's due, or
    /// its link's, which its row's word holds where faces may be many. A word that came is one
    /// re-armed from elsewhere or a deadline to judge, which the step reads and holds again: it is
    /// compared in its own unit, on the epoch the pass's reading is held on beside it.
    #[inline(always)]
    fn step_due(&self, face: &DirectFace<L, C, Abi>, pass: &QuietPass<'_>) -> bool {
        let due = pass.now_us >= face.words.read.due.pump_us();
        #[cfg(any(feature = "listen", feature = "group"))]
        let due = due || wz_session_core::due_word::is_due(&face.words.due_word.0, pass.now_ms);
        due
    }

    /// Whether the link whose read told `read` waits for the holder of its face's place, which
    /// wakes the reader and names no face, so the pass after steps it whatever its wait found
    /// (`ReadFacts::waits_for_place`): never where no other thread's send holds a place.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn waits_for_place(read: ReadFacts) -> bool {
        cfg!(wz_place_waits) && read.waits_for_place
    }

    /// Whether a pass at `pass`'s reading steps `face`'s pump, its read slot held, with nothing of
    /// the session held: the pass's wait found the face's entry ready, or every face as
    /// ready; the face gives no entry of its own a wait could find (a link that waits in its own
    /// loop, or none); its facts, `read`, say its link holds input already taken from its stack or
    /// waits for a buffer or for the holder of its place, or it owes its stack a write; or its own
    /// time came (`due`, `Self::step_due`). A chain staged in its Router is the pump's due (`Self::walk`). What the
    /// caller holds is asked first, and what the wait's entry names last: a face the wait found
    /// ready asks its row nothing.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn step_owed(
        &self,
        face: &DirectFace<L, C, Abi>,
        pass: &QuietPass<'_>,
        read: ReadFacts,
        due: bool,
    ) -> bool {
        let facts = face.site.facts();
        #[cfg(wz_runtime_link_owes)]
        let owes = || facts.owes_write();
        #[cfg(not(wz_runtime_link_owes))]
        let owes = || false;
        due || pass.every
            || pass.ready.contains(face.words.row)
            || read.holds_input
            || read.waits_for_buffer
            || Self::waits_for_place(read)
            || owes()
            || facts.wait().is_none()
    }

    /// Whether `face`'s row is owed a look that no entry of a wait and no time of its life bring:
    /// its link's end is over and no look read it (`Self::look` serves it), or the placing of its
    /// link was left to its place.
    #[inline(always)]
    fn look_unwaited(face: &DirectFace<L, C, Abi>) -> bool {
        face.words.owes.word().link_over() || Self::placing_left(face)
    }

    /// A look at the link's life under the session's lock: what the link brings, or the open where
    /// the life was not opened yet (`Self::look_input`), told to the life and its effects carried
    /// out. Whether a look is owed is its caller's to judge (`Self::row_turn`): one that brings
    /// nothing ahead of the life's time moves nothing. The session's bookkeeping is no
    /// look's: its own entry's (`Self::serve_session`), or, where the dial role's face is the only
    /// face, the pass's (`Self::pass_books`). What the life
    /// names is carried out by the look itself: under the lock as the life names it, and what calls
    /// the program once the lock is let go of, before the face's step hands out what it reads after
    /// the change. The look waits for no link's room: a let go or a placing of the link it makes takes
    /// the face's place by a try, and what the try finds held is left to the place
    /// (`Self::begin_handshake`, `Self::leave_placing`), and the place a joined link leaves its
    /// face's links under is waited for before the session's lock, for the one write a send holds it
    /// for (`Self::lock_parting`). The look's reading of the clock is left in
    /// `walk`; `Err` where the session closed or ended at the look, which keeps why
    /// (`EngineHalf::ended_by`). Out of line: each turn that looks, and the open, calls this one
    /// body rather than a copy of it.
    #[inline(never)]
    fn look(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        #[cfg(any(feature = "listen", feature = "group"))] walk: &mut RowWalk,
    ) -> Result<(), SessionClosed> {
        #[cfg(feature = "group")]
        let grouped = face.words.read.marks.kind() == RowKind::Group;
        #[cfg(all(test, feature = "group"))]
        if grouped {
            self.takes.group_looks.fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(all(test, feature = "std", any(wz_face_places, wz_dial_alone)))]
        if face.words.owes.word().link_over() {
            self.takes.before_ended_look();
        }
        #[cfg(all(test, feature = "std", wz_joins_apart, wz_face_places))]
        if self.takes.before_join.is_set()
            && face.site.facts().joins()
            && !face.joined()
            && self
                .live()
                .is_some_and(|held| !Self::link_up(&held.0, face))
        {
            if let Some(hook) = self.takes.before_join.take() {
                hook(face.at());
            }
        }
        // The row's send place holds the link of a group's join: taken before the session's lock,
        // as every send on the row takes them, and waited for, since a group's look is made only
        // where its join changes. The session's lock keeps it where no send waits for a place.
        #[cfg(all(feature = "group", wz_place_waits, wz_send_lock))]
        let send_held = grouped.then(|| self.send_held());
        #[cfg(all(feature = "group", wz_place_waits))]
        let mut placing = grouped.then(|| face.site.hold_for_placing());
        #[cfg(all(not(feature = "group"), wz_place_waits))]
        let mut placing = None;
        #[cfg(wz_joins_apart)]
        let mut joined_to = None;
        #[cfg(all(wz_joins_apart, wz_send_lock))]
        let mut parting_send = None;
        #[cfg(wz_joins_apart)]
        let mut held = self.lock_parting(
            face,
            &mut placing,
            &mut joined_to,
            #[cfg(wz_send_lock)]
            &mut parting_send,
            || self.live().ok_or(SessionClosed),
        )?;
        #[cfg(not(wz_joins_apart))]
        let mut held = self.live().ok_or(SessionClosed)?;
        let core = &mut held.0;
        // Whether the session goes on without the group is read of what it holds now.
        #[cfg(feature = "group")]
        if grouped {
            core.rest_unreached(face.at(), Without::Listen(Some(face.at())));
        }
        // The read's last step of the link, made with nothing of the session held, may have
        // ended its session: the face no longer stands from here on, though its link has its
        // Close still to write. Read off the read's own handle on the link's actions, so the
        // look lends nothing of the face's send place. A face whose link ends while links of
        // other rows joined it goes on over them.
        #[cfg(wz_face_joins)]
        let carried = face.carry_over(
            slot,
            #[cfg(wz_joins_apart)]
            placing.is_some(),
        );
        let cause = end_cause_of(slot);
        #[cfg(all(wz_face_joins, feature = "connectivity"))]
        if carried {
            core.own_link_left(face.at(), cause);
        }
        #[cfg(all(wz_face_joins, not(feature = "connectivity")))]
        let _ = carried;
        #[cfg(wz_face_joins)]
        let established = stands_of(slot) || face.goes_on_joined(slot);
        #[cfg(not(wz_face_joins))]
        let established = stands_of(slot);
        core.end_closed_facts(face.at(), established, cause, closed_whole_of(slot));
        let now_us = core.now_us();
        let input = self.look_input(
            face,
            core,
            #[cfg(any(feature = "listen", feature = "group", wz_place_waits))]
            slot,
            now_us,
            #[cfg(wz_place_waits)]
            &mut placing,
        );
        // A call of its own, so its frame is not under the two deepest calls a look makes: the
        // placing of a link taken off a port (`Self::look_input`, above) and the replay's turn
        // (`Self::replay_face`, below).
        let LifeLooked {
            ended,
            replays,
            brought_up,
            #[cfg(feature = "group")]
            group_up,
            #[cfg(feature = "listen")]
            settled,
        } = self.look_life(
            face,
            slot,
            core,
            #[cfg(wz_place_waits)]
            LookPlaces {
                placing: &mut placing,
                #[cfg(wz_joins_apart)]
                joined_to: &mut joined_to,
            },
            input,
            now_us,
        );
        // The lists the new link has the gossip owe are the faces' debts before the look lets go
        // of the session's lock, so no message decided once the link is seen up overtakes one.
        #[cfg(feature = "gossip")]
        if brought_up {
            self.gossip_owes_faces(core);
        }
        // What the look hands out once its lock is let go of, read under it: the tokens a lost
        // link left to retract, the gets it ended with a link it lost, and
        // whether the engine's router holds the face's link.
        #[cfg(feature = "liveliness")]
        let retracts = core.faces.retracting();
        let gets_ended = self.ended_gets(core);
        #[cfg(feature = "router")]
        let mut up = Self::link_up(core, face);
        #[cfg(feature = "router")]
        if brought_up || !up {
            self.hold_first_south(core, face, up, now_us);
        }
        // Let go of before what the look came to is carried out: a turn of the replay takes the
        // place again.
        #[cfg(wz_place_waits)]
        drop(placing);
        #[cfg(wz_joins_apart)]
        drop(joined_to);
        drop(held);
        #[cfg(all(feature = "group", wz_place_waits, wz_send_lock))]
        drop(send_held);
        // After the session's lock, as a send lets them go; before the replay, whose turn takes it.
        #[cfg(all(wz_joins_apart, wz_send_lock))]
        drop(parting_send);
        // Where nothing is kept of what a face is owed, its list goes before the rest of the look
        // sends or hands out anything.
        #[cfg(all(feature = "gossip", wz_told_at_once))]
        if brought_up {
            self.carry_lists();
        }
        // Before the replay writes the new face its list, which opens it to every send.
        #[cfg(all(feature = "gossip", not(wz_told_at_once)))]
        if brought_up {
            self.tell_older_lists(Some(face.at()));
        }
        // A Final left in its row goes at the face's look too, so one whose link had no room is
        // sent again however quiet the faces' input is.
        #[cfg(wz_owes_answers)]
        self.send_answers_owed();
        #[cfg(all(test, feature = "std"))]
        if brought_up {
            self.takes.brought_up();
        }
        // A lost link's tokens go before anything a link brings after the loss, and with a loss
        // that ended the session too.
        #[cfg(feature = "liveliness")]
        if retracts {
            self.hand_lost_tokens();
        }
        // The gets the look ended, a session it ended included: told by the look that ended them.
        self.end_gets(gets_ended);
        // The link the look brought up or lost, told before the face's step hands out anything
        // it reads after the change, the loss that ended the session's too.
        self.tell_faces();
        #[cfg(test)]
        if !ended && replays {
            self.takes.replay_holds.fetch_add(1, Ordering::Relaxed);
        }
        // Whether the link the look brought up stands past the turn of the replay it owes. The
        // turn goes through the link's wire, its place taken before the session's lock as every
        // operation's send takes it, so the look's lock was let go of first. A turn that ended the
        // link has the life looked at at once. A look that ended the session brought no link up.
        let stands = if ended || !replays {
            false
        } else if self.replay_face(face.at(), now_us) == Some(TurnEnd::EndsLink) {
            self.arm_life(face, now_us);
            // The router lets go of a link the replay's turn ended, as of one the look lost.
            #[cfg(feature = "router")]
            {
                up = false;
            }
            false
        } else {
            brought_up
        };
        // The router is handed the link the look brought up, or what the look carried out ended,
        // with nothing but the read slot held: its hold of the face reads the face through the
        // face's send place.
        #[cfg(feature = "router")]
        self.hold_in_router(face, up, brought_up);
        #[cfg(feature = "group")]
        if grouped && !ended {
            self.tell_group(face, slot, group_up);
        }
        // What the open waits for (`Self::open_links`): the dial role's link standing past its
        // replay's first turn, or, where the open listens, its life settled with no link.
        #[cfg(feature = "listen")]
        let opened = stands || settled;
        #[cfg(not(feature = "listen"))]
        let opened = stands;
        // The dial role's face, the one whose look the open waits on.
        // A session that dials nothing had none to wait on, whichever face took its first place.
        if opened && face.at() == 0 {
            self.dial_opened.store(true, Ordering::Release);
        }
        if ended {
            return Err(SessionClosed);
        }
        self.settle_opening()?;
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            walk.looked_us = Some(now_us);
        }
        Ok(())
    }

    /// The look at `face`'s life itself (`Self::look`), under the session's lock its caller holds
    /// and keeps: what the link brought, `input` read at `now_us`, told to the life, its effects
    /// carried out, and the row's next look armed. What it leaves its caller to carry out is what
    /// it answers. Out of line where the engine's threads read, which keeps its frame off the stack of
    /// the calls the look makes before and after it.
    #[cfg_attr(feature = "threads", inline(never))]
    #[cfg_attr(not(feature = "threads"), inline(always))]
    fn look_life<#[cfg(wz_place_waits)] 'p>(
        &self,
        #[cfg(wz_place_waits)] face: &'p DirectFace<L, C, Abi>,
        #[cfg(not(wz_place_waits))] face: &DirectFace<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        core: &mut EngineState<L, C, Abi>,
        #[cfg(wz_place_waits)] places: LookPlaces<'_, 'p, L, C, Abi>,
        input: LinkInput,
        now_us: u64,
    ) -> LifeLooked {
        #[cfg(feature = "group")]
        let grouped = face.words.read.marks.kind() == RowKind::Group;
        // Whether the session ended at this look.
        let mut ended = false;
        // Whether the link is owed a turn of its replay: brought up by this look, or its paced
        // turn due.
        let mut replays = false;
        // Whether this look brought the link up.
        let mut brought_up = false;
        // Whether this look found the group joined, which is asked what a new link is.
        #[cfg(feature = "group")]
        let mut group_up = false;
        // Whether the face's place holds nothing a later look reads: its life idle or closed, no
        // link made and held, no dial under way. A look whose face went reads it so.
        #[cfg(any(feature = "listen", feature = "group"))]
        let mut rests = true;
        // Whether the face holds no link now, made or placed: the end of the last one was read by
        // this look.
        let mut linkless = false;
        // Whether the life settled with no link (`settled_without_link`).
        #[cfg(feature = "listen")]
        let mut settled = false;
        #[cfg(test)]
        core.engine.link_polls.set(core.engine.link_polls.get() + 1);
        let looked = core.look(
            face.at(),
            input,
            now_us,
            &mut DirectIo {
                engine: self,
                face,
                slot: &mut *slot,
                #[cfg(wz_place_waits)]
                placing: places.placing,
                #[cfg(wz_joins_apart)]
                joined_to: places.joined_to,
            },
        );
        // The face's place as the life's look left it, reached once for all the look
        // reads of it.
        let links = &mut core.engine.transport.links;
        let mut wake_us = None;
        if let Some(place) = links.face_mut(&mut core.faces, face.at()) {
            // Told established and up after it: of this look's inputs, the one that brings a
            // link up, whose peer is owed the replay's first turn.
            brought_up =
                input == LinkInput::Established && matches!(place.life.phase(), LinkPhase::Up);
            replays = brought_up || place.replay.turn_due(now_us / 1000);
            // A dial that names its answer to the read's wait is owed a look by its deadline: the
            // look its answer brings is that wait's.
            wake_us = if links.dial_names_answer(&place.dial) {
                place.life.dial_deadline()
            } else {
                None
            }
            .or_else(|| place.life.wake_at(now_us));
            linkless = matches!(place.link, Link::Idle | Link::Dialing);
            #[cfg(any(feature = "listen", feature = "group"))]
            {
                rests = !matches!(place.link, Link::Dialing | Link::Made(_))
                    && matches!(place.life.phase(), LinkPhase::Idle | LinkPhase::Closed);
            }
            #[cfg(feature = "listen")]
            {
                // Of the dial role's face, the one whose look the open waits on
                // (`Self::open_links`).
                settled = place.id == DIAL_FACE && settled_without_link(&place.life);
            }
            // An up link's life has no wake of its own, and the turn of a replay that another write
            // took leaves the next one to be armed here.
            if wz_session_core::replay_pacing::ReplayPacing::REACHABLE
                && !replays
                && wake_us.is_none()
            {
                wake_us = place
                    .replay
                    .next_turn_ms()
                    .map(|due_ms| due_ms.saturating_mul(1000));
            }
        }
        // A group's place holds no link, and its life is read as a link's is.
        #[cfg(feature = "group")]
        if let Some(place) = core.faces.get(face.at()).filter(|_| grouped) {
            group_up =
                input == LinkInput::Established && matches!(place.life.phase(), LinkPhase::Up);
            wake_us = place.life.wake_at(now_us);
        }
        match looked {
            // The life's next look armed at the wake the answer named, the pace of a dial whose
            // stack gives no word of it. The answer of one that does has the next step look
            // (`Self::dial_answered`), as each step asks where it makes no wait
            // (`Self::ask_dial_at_step`).
            Ok(()) => {
                // A row that waits on a place is looked at again as that place's holder
                // wakes the read (`Self::leave_placing`, `Self::pay_joined`), not at the
                // life's time, which asks at once for the dial it made: the read waits for
                // no send.
                #[cfg(wz_place_waits)]
                let wake_us = wake_us.filter(|_| !Self::waits_on_a_place(face));
                self.arm_life(face, wake_us.unwrap_or(u64::MAX));
            }
            // The look ended the session, why the last endpoint came to no link kept: the
            // face's life is due no more, and the link it brought up is owed nothing.
            Err(SessionEndedBy(refusal)) => {
                face.words.read.due.life.clear();
                self.end_with_links();
                #[cfg(feature = "group")]
                let refusal = if grouped {
                    refusal.map(|why| group_refusal(face.at(), why))
                } else {
                    refusal
                };
                let why = walk_ended(refusal);
                // Of an opening the session's steps make, what its open would have answered.
                let why =
                    if held::RETURNS && self.links_held.load(Ordering::Relaxed) == held::OPENING {
                        dial_refusal(why, core.fails_on_its_dials())
                    } else {
                        why
                    };
                core.engine.ended_by = Some(why);
                (replays, brought_up) = (false, false);
                ended = true;
            }
        }
        #[cfg(feature = "group")]
        if grouped && !ended {
            self.group_looked(face, slot, core);
        }
        // The end of the link the face no longer holds is served: left standing until the next link
        // is placed, it would have every pass look at the face, whose next look is its life's time
        // (`Self::look_unwaited`). A send that still holds the row's place reads the end through its
        // parts, so it stands until they went.
        #[cfg(feature = "threads")]
        let linkless = linkless && !face.words.actions_placed.load(Ordering::Acquire);
        if linkless {
            face.words.owes.ready_link();
        }
        // The endpoints besides the one the dial role's face settled on are given their faces by
        // the look that found that face up or held, under the hold it has, as zenoh-pico adds
        // its peers once its first transport stands: no turn of the session's own entry
        // is owed for them, and each face's first look dials. One past the session's places is
        // given its face by the look that takes another out. A face makes a free place's row
        // and asks no read slot, so the slot held here holds back none of them.
        #[cfg(feature = "listen")]
        if !ended && self.begins_dials() {
            self.seat_besides(core);
        }
        // A life standing by is not at rest: it dials again once no other face holds its
        // node, which only a look at it reads.
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            let rests = face.words.read.due.life_us() == u64::MAX
                && records_of(slot).is_none()
                && slot.rx().chains_due_ms() == u64::MAX
                && rests
                && !Self::waits_on_a_place(face);
            // A group's row rests for its life (`PumpRows::any_awake`): it holds no link a wait
            // names.
            #[cfg(feature = "group")]
            let rests = grouped || rests;
            self.direct.set_rests(face, rests);
        }
        LifeLooked {
            ended,
            replays,
            brought_up,
            #[cfg(feature = "group")]
            group_up,
            #[cfg(feature = "listen")]
            settled,
        }
    }

    /// Have `face`'s life looked at no later than `at_us`: its row's entry, which a wait reads
    /// off the row.
    #[inline(always)]
    pub(super) fn arm_life(&self, face: &DirectFace<L, C, Abi>, at_us: u64) {
        face.words.read.due.life.set(at_us);
        #[cfg(any(feature = "listen", feature = "group"))]
        self.stirred.stir();
    }

    /// Whether the session's record of `face` holds its link up (`LinkPhase::Up`), read under the
    /// session's lock `core`: what the engine's router holds a face's link by, and what says a link
    /// established may yet join another face.
    #[cfg(any(feature = "router", wz_joins_apart))]
    pub(super) fn link_up(core: &EngineState<L, C, Abi>, face: &DirectFace<L, C, Abi>) -> bool {
        core.faces
            .face(face.at())
            .is_some_and(|place| matches!(place.life.phase(), LinkPhase::Up))
    }

    /// `f` over every face a read turns with the read slot of each held, so no read of any runs beside
    /// it: called in the reader's seat, with none of them held by the caller. A slot a read that stood
    /// up holds still is waited for where `waits`; elsewhere nothing is made and `None` answers.
    #[cfg(feature = "router")]
    pub(super) fn with_faces_lent<U>(
        &self,
        waits: bool,
        f: impl FnOnce(&[&DirectFace<L, C, Abi>]) -> U,
    ) -> Option<U> {
        #[cfg(test)]
        if !waits && self.takes.lends_no_slot.load(Ordering::Relaxed) {
            return None;
        }
        let (mut faces, mut slots) = (Vec::new(), Vec::new());
        for face in self.turned() {
            #[cfg(wz_leaders)]
            let slot = if waits {
                face.hold_slot()
            } else {
                face.try_slot()?
            };
            // The seat is every slot's guard where one reader reads.
            #[cfg(not(wz_leaders))]
            let slot = {
                let _ = waits;
                face.hold_slot()
            };
            slots.push(slot);
            faces.push(face);
        }
        Some(f(&faces))
    }

    /// Hand the engine's router `face`'s link where it is up, as a look of the face does, its caller
    /// in the reader's seat and the face's read slot held: whether the router holds the link.
    #[cfg(feature = "router")]
    pub(super) fn route_face(&self, face: &DirectFace<L, C, Abi>) -> bool {
        let _slot = face.hold_slot();
        let up = self.live().is_some_and(|held| Self::link_up(&held.0, face));
        self.hold_in_router(face, up, false);
        face.words.routed.load(Ordering::Relaxed)
    }

    /// Have `face`'s pump stepped no later than `at_us`, as [`Self::arm_life`] arms its life.
    #[inline(always)]
    fn arm_pump(&self, face: &DirectFace<L, C, Abi>, at_us: u64) {
        face.words.read.due.pump.set(at_us);
    }

    /// Have the one face looked at by the step the program makes now (`SessionDrive::step_once`)
    /// where its dial is under way. A program that drives the session hands in its answer to a
    /// dial between its steps, and a step bounded at nothing makes no wait here that would find
    /// that answer (`PendingDial::answer_wait`), so the dial's own look time would leave a refusal
    /// or a link made unread by every step its clock has not moved past. A build that takes faces
    /// makes that wait, whose answer has the face looked at (`Self::dial_answered`).
    #[cfg(not(any(feature = "listen", feature = "group")))]
    pub(super) fn ask_dial_at_step(&self) {
        let face = self.direct.dial();
        if face.site.facts().read().established {
            return;
        }
        let dials = self.live().is_some_and(|held| {
            held.0
                .faces
                .face(face.at())
                .is_some_and(|record| matches!(record.link, Link::Dialing))
        });
        if dials {
            self.arm_life(face, 0);
        }
    }

    /// Have `face`'s pump stepped no later than `at_us`, an earlier due its entry holds kept:
    /// what a sender on another thread that made the pump due arms, beside the holder of the read
    /// slot, which arms the due a step leaves (`Self::arm_pump`).
    #[cfg(any(not(wz_told_at_once), wz_face_joins))]
    #[inline(always)]
    fn arm_pump_earlier(&self, face: &DirectFace<L, C, Abi>, at_us: u64) {
        face.words.read.due.pump.lower(at_us);
        #[cfg(any(feature = "listen", feature = "group"))]
        self.stirred.stir();
    }

    /// The end of every pass's steps, the walk's (`Self::pump`), the sole reader's in its
    /// seat (`Self::lead`) and a claimed face's (`Self::step_lent`): in the one-lock form, a
    /// publish dropped behind a send on one face and kept for the others sent where no publish
    /// held the session since to send it (`Session::hand_off`). One body, so no pass leaves such
    /// a publish to wait for the next publish.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn settle_pass(&self) {
        #[cfg(all(feature = "push", wz_one_lock))]
        self.send_handed_owed();
    }

    /// What a step's report reads of the session after the step: [`StepReport::next_due_ms`] as a
    /// read's wait reads it (`Self::seat_wait`), 0 with input held, else the earliest of the faces'
    /// dues and the session's own, from `now_us`, the step's last reading of the clock, read here
    /// where the step left none (0); and how many links are up, `None` once the session closed.
    /// Read off the rows and what the session's last hold left (`SessionDue`), so a step with
    /// nothing to do takes the session not once. A session that joins groups is held once, for
    /// their input and their life, and its clock read after the wait a group's receive may have
    /// made. A step that found nothing left how long nothing is due (`StepRead::left_us`), and no row
    /// is read again for it.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(crate) fn report_read(&self, read: StepRead) -> (u32, Option<u16>) {
        if self.closed.load(Ordering::Acquire) {
            return (u32::MAX, None);
        }
        let links = self.due.links.load(Ordering::Acquire);
        if let Some(left_us) = read.left_us {
            return (
                wz_runtime_coop::session_drive::wait_ms(left_us.get()),
                Some(links),
            );
        }
        let now_us = read.now_us;
        #[cfg(feature = "group")]
        let (groups_hold, links, now_us) = if self.joins_groups {
            let Some(held) = self.live() else {
                return (u32::MAX, None);
            };
            (
                held.0.groups_hold_input(self.unread_rows(NONE_LENT)),
                links.saturating_add(told_links(super::groups_up(&held.0.faces))),
                0,
            )
        } else {
            (false, links, now_us)
        };
        #[cfg(not(feature = "group"))]
        let groups_hold = false;
        let due_us = if groups_hold {
            0
        } else {
            let now_us = if now_us == 0 {
                self.due.now_us()
            } else {
                now_us
            };
            self.due_left_us(self.rows_due_us(), now_us)
        };
        // The program reads it in milliseconds: the one conversion, rounded up.
        (wz_runtime_coop::session_drive::wait_ms(due_us), Some(links))
    }

    /// What a step's report reads of the session after the step, under one hold of it:
    /// [`StepReport::next_due_ms`] as a read's wait reads it, 0 with input held, else the earliest of
    /// the faces' dues and the session's own; and how many links are up, `None` once it closed.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    pub(crate) fn report_read(&self, _read: StepRead) -> (u32, Option<u16>) {
        let due_us = (!self.holds_input()).then(|| self.due_us_unheld());
        let Some(mut held) = self.live() else {
            return (due_us.map_or(0, |_| u32::MAX), None);
        };
        // The program reads it in milliseconds: the one conversion, rounded up.
        let due_ms = due_us.map_or(0, |due_us| {
            wz_runtime_coop::session_drive::wait_ms(held.0.left_us(due_us))
        });
        (due_ms, Some(told_links(Self::links_up_in(&held.0))))
    }

    /// The faces' due a step's report bounds the session's own by
    /// (`Self::report_read`), read with nothing of the session held.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    fn due_us_unheld(&self) -> u64 {
        // A reader in the seat serves its faces' dues: nothing more is due here. Where reads lead
        // and follow each other, the read stepping the face holds its slot with the seat free,
        // and serves its dues; a callback inside that step asks here, on the thread holding it.
        let due_us = {
            let face = self.direct.dial();
            self.seat.sit(self).map_or(u64::MAX, |_seat| {
                #[cfg(wz_leaders)]
                {
                    face.try_slot()
                        .map_or(u64::MAX, |_held| self.row_due_us(face))
                }
                #[cfg(not(wz_leaders))]
                {
                    let _held = face.hold_slot();
                    self.row_due_us(face)
                }
            })
        };
        #[cfg(feature = "threads")]
        self.hand_over_close();
        due_us
    }

    /// What a driven read's driver waits on before its next turn (`driven-reader`): the wait the
    /// read would make now over every face and port, for at most `most_us` microseconds, gathered
    /// as the read gathers it and handed to `each`, entry by entry, rather than made; the bound of
    /// that wait. `0` where a link holds input already, so the driver turns again at once, and a
    /// millisecond where a read beside the driver holds the reader's seat or a group's receive is
    /// what the read would wait in, which no handle names. `Err` once the session is closed.
    ///
    /// Where the session keeps its own entries in the reader's seat, the wait is the seat's
    /// (`Self::seat_wait`), as the read's would be.
    #[cfg(feature = "driven-reader")]
    pub(super) fn driven_waits(
        &self,
        most_us: u64,
        each: impl FnMut(LinkWait),
    ) -> Result<u32, SessionClosed> {
        let waits = self.driven_waits_seated(most_us, each);
        #[cfg(feature = "threads")]
        self.hand_over_close();
        waits
    }

    /// [`Self::driven_waits`] up to the reader's stand-up.
    #[cfg(feature = "driven-reader")]
    fn driven_waits_seated(
        &self,
        most_us: u64,
        mut each: impl FnMut(LinkWait),
    ) -> Result<u32, SessionClosed> {
        let Some(mut seat) = self.sit_to_read(0) else {
            return took_nothing(Err(self.reads_nothing())).map(|_| driven_look_ms(most_us));
        };
        let own: &mut ReaderOwn = &mut seat;
        #[cfg(feature = "group")]
        let mut awaits = None;
        #[cfg(any(feature = "listen", feature = "group"))]
        let Some((bound, ..)) = self.seat_wait(
            own,
            NONE_LENT,
            most_us,
            #[cfg(feature = "group")]
            &mut awaits,
            &mut 0,
        ) else {
            return Err(SessionClosed);
        };
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let bound = self.one_face_rows(own, NONE_LENT, most_us)?;
        #[cfg(feature = "group")]
        if awaits.is_some() {
            return Ok(driven_look_ms(most_us));
        }
        let Some(us) = bound else {
            return Ok(0);
        };
        own.room.iter().copied().for_each(&mut each);
        // The driver is the program, whose wait counts milliseconds: the one conversion.
        Ok(wz_runtime_coop::session_drive::wait_ms(us))
    }

    /// One look at the row of each face the read may turn, as its wait begins, with nothing of the
    /// session held, a face whose row is `lent` to another read's step passed over: its dues are
    /// that step's, and a wait bounded by them would end at once, again and again, while the step
    /// holds the face. The look brings `due_us` down to the earliest of the rows' dues, and sets
    /// `owes` where a face is owed a look no wait brings (`Self::look_unwaited`). What the rows told
    /// of the faces' entries (`wz_runtime_coop::faces::gather_faces`); `None` where a face holds
    /// input already, so there is no wait.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn look_rows(
        &self,
        lent: impl RowsLent,
        due_us: &mut u64,
        owes: &mut bool,
    ) -> Option<wz_runtime_coop::faces::FacesNamed> {
        use wz_runtime_coop::faces::FacesNamed;
        let mut named = if lent.none() {
            FacesNamed::NO_ROW
        } else {
            FacesNamed::UNTOLD
        };
        for face in self.direct.walked().filter(|face| !lent.holds(face.at())) {
            // A row that rests has no due and is owed no look: its count alone is read.
            if !face.words.read.marks.turned() {
                let row = face.site.facts().at_rest(face.at());
                named = named.and(row.at, row.told);
                continue;
            }
            let look = face.site.facts().look_row();
            if look.holds {
                return None;
            }
            *due_us = (*due_us).min(self.row_waits_until(face, look.established));
            *owes |= Self::look_unwaited(face);
            named = named.and(face.at(), look.told);
        }
        Some(named)
    }

    /// The earliest due of `face`'s row, as `Self::row_due_us` reads it, for a wait: its link's
    /// word read anew first where the link left it so, in the reader's seat. `established`: whether
    /// the row's facts say its link is.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn row_waits_until(&self, face: &DirectFace<L, C, Abi>, established: bool) -> u64 {
        face.words
            .read
            .due
            .earliest_us()
            .min(face.held_word_due_us(self.epoch_us, established))
    }

    /// The faces' entries of a wait, each read off its row with nothing of the session held
    /// (`read_row`), a face whose row is `lent` passed over: read where the rows told other entries
    /// than the reader has (`Self::look_rows`), or its session's entries are put anew too. The same
    /// walk reads the rows' dues into `due_us`, as the look does. It sets `owes` where the next pass may owe a face a
    /// turn whatever the wait finds: its link waits for another's buffer, for the holder of its
    /// face's place, or for its own room, as it owes its stack a write, or a look is owed it
    /// (`Self::look_unwaited`). A row that holds no link is owed none before its life's time, which
    /// its due holds, or its dial's answer, which the wait names: a turn made earlier reads nothing (`Self::row_turn`).
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(always)]
    fn face_entries<'s>(
        &'s self,
        lent: impl RowsLent + 's,
        due_us: &'s mut u64,
        owes: &'s mut bool,
    ) -> impl Iterator<Item = wz_runtime_coop::faces::RowRead> + 's {
        use wz_runtime_coop::faces::FaceEntry;
        #[cfg(test)]
        self.takes
            .faces_entries_read
            .fetch_add(1, Ordering::Relaxed);
        self.direct
            .walked()
            .filter(move |face| !lent.holds(face.at()))
            .map(move |face| {
                let mut row = if face.words.read.marks.turned() {
                    let established = face.site.facts().read().established;
                    *due_us = (*due_us).min(self.row_waits_until(face, established));
                    let row = self.read_row(face);
                    *owes |= Self::look_unwaited(face)
                        || match &row.entry {
                            // A row that told its count waits for its input and no more.
                            Some(FaceEntry::Wait { on, .. }) => {
                                on.room
                                    || (row.told.is_none()
                                        && Self::waits_for_place(face.site.facts().read()))
                            }
                            Some(FaceEntry::Unnamed) => true,
                            _ => false,
                        };
                    row
                } else {
                    face.site.facts().at_rest(face.at())
                };
                // A walk that passed a row over does not tell the entries of the next.
                if !lent.none() {
                    row.told = None;
                }
                row
            })
    }

    /// Whether a face the read may turn holds input its link already took from its stack, as the
    /// face's read last told it (`DirectFace::tell_facts`), read with nothing of the session
    /// held, a face the router does not read now passed over, as its input waits for the router to
    /// let it go: what a program reads to know a step has work (`Self::holds_input`). A read's wait
    /// reads the same in the walk that gathers its faces' half (`Self::seat_wait`). A test may
    /// have every read find it so (`Takes::input_held`).
    #[inline(always)]
    fn faces_hold_input(&self) -> bool {
        #[cfg(test)]
        if self.takes.input_held.load(Ordering::Relaxed) {
            return true;
        }
        #[cfg(feature = "router")]
        let unread = self.unread_rows(NONE_LENT);
        let holds = |face: &DirectFace<L, C, Abi>| {
            #[cfg(feature = "router")]
            if unread.holds(face.at()) {
                return false;
            }
            face.site.facts().read().holds_input
        };
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.direct.walked().any(holds)
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            holds(self.direct.dial())
        }
    }

    /// Whether the session holds input its next read takes at once, with no wait: input a face's
    /// link took from its stack and has not read through, what the program queued on a link of
    /// its own transport and no step read, or input its links hold that the session's own wait
    /// counts as there (`TransportState::holds_input`). What a program that steps the session
    /// reads to know a step now has work, and a simulated world whether the session rests. Input
    /// still in the system's sockets is the system's to tell.
    pub fn holds_input(&self) -> bool {
        self.faces_hold_input() || self.groups_hold_input()
    }

    /// Whether a face's read stopped for room, as its read last told it
    /// (`Session::reads_stop_for_room`): what a test waits for before it sends what is to stay in
    /// the stream.
    #[cfg(all(test, feature = "std", wz_owes_answers))]
    pub(crate) fn reads_stopped_for_room(&self) -> bool {
        let stopped = |face: &DirectFace<L, C, Abi>| face.site.facts().read().reads_stopped;
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.direct.walked().any(stopped)
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            stopped(self.direct.dial())
        }
    }

    /// `lent` with the rows the engine's router does not read now, whose input waits for the
    /// router to let it go: what a look at the input the faces and groups hold passes over.
    #[cfg(feature = "router")]
    #[inline(always)]
    fn unread_rows<R: RowsLent>(&self, lent: R) -> super::router_role::GatedRows<'_, R, L, C, Abi> {
        self.gated_rows(lent)
    }

    /// `lent` itself: no router holds back a group's read.
    #[cfg(all(feature = "group", not(feature = "router")))]
    #[inline(always)]
    fn unread_rows<R: RowsLent>(&self, lent: R) -> R {
        lent
    }

    /// Whether a group took a datagram its next step reads (`Groups::groups_hold_input`), one the
    /// router does not read now passed over: none in a build without groups.
    fn groups_hold_input(&self) -> bool {
        #[cfg(feature = "group")]
        {
            self.live()
                .is_some_and(|held| held.0.groups_hold_input(self.unread_rows(NONE_LENT)))
        }
        #[cfg(not(feature = "group"))]
        {
            false
        }
    }

    /// Whether a group of the session is joined, or a link of it is up, as the reads of its faces
    /// last told it (`SiteFacts::read`): what a read its program steps reads by
    /// (`Session::read_took`), read with nothing of the session held.
    #[cfg(not(feature = "threads"))]
    pub(super) fn told_link_up(&self) -> bool {
        #[cfg(feature = "group")]
        if self.joins_groups && self.groups_joined.load(Ordering::Acquire) {
            return true;
        }
        let up = |face: &DirectFace<L, C, Abi>| face.site.facts().read().established;
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.direct.walked().any(up)
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            up(self.direct.dial())
        }
    }

    /// Whether a face's link owes its stack the rest of a frame it was handed, as its writers last
    /// told the face's facts (`SiteFacts::owes_write`), read with nothing of the session held.
    /// With [`Self::holds_input`], what a simulated world reads to tell whether the session rests.
    pub fn owes_write(&self) -> bool {
        let owes = |face: &DirectFace<L, C, Abi>| {
            let facts = face.site.facts();
            #[cfg(wz_runtime_link_owes)]
            if facts.owes_write() {
                return true;
            }
            facts.read().waits_for_room
        };
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.direct.walked().any(owes)
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            owes(self.direct.dial())
        }
    }

    /// The rooms the walks of the session's faces leave a Query in (`RowBody::ask_room`), read and
    /// written as bytes while nothing reads the session. Compiled where its reader is:
    /// `tests::direct_receive`.
    #[cfg(all(test, feature = "std", feature = "push", feature = "queryable"))]
    pub(crate) fn ask_rooms(&self) -> std::vec::Vec<NonNull<AskRoom>> {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.direct
                .walked()
                .map(|face| face.body.ask_room())
                .collect()
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        {
            std::vec![self.direct.dial().body.ask_room()]
        }
    }

    /// The walk of the link's row `read` of `face` at the reading of `pass`: `input` walked by the row's receive
    /// (`LinkRx`), each record handed to the hand of the row (`DirectSink`), made of the link's
    /// records beside the receive (`Self::hand_of`), and holding `held`, the session's lock the
    /// walk is made under where it holds one. A link the engine's router holds, `router`, is read
    /// through the router's read of its face, which routes each record and hands the session's hand
    /// every other event. The face's input and its own time served alone are walked by one hand of
    /// one type, so the receive's bookkeeping is one body for both. What the walk came to; `None`,
    /// with nothing walked, where the row holds no link's records. A group's row is stepped by one
    /// walk of its own reads (`Self::step_group`).
    // Out of line: the one body of every link's walk.
    #[inline(never)]
    fn walk_read(
        &self,
        face: &DirectFace<L, C, Abi>,
        read: &mut RowRead<L, C, Abi>,
        input: ThroughInput,
        pass: &QuietPass<'_>,
        #[cfg(feature = "threads")] held: Option<super::CoreGuard<'_, L, C, Abi>>,
        #[cfg(feature = "router")] router: Option<&super::router_role::CoopRouter<L, C, Abi>>,
    ) -> Option<Walked> {
        // The row's receive judges each unit by the gates of the row's peer.
        // SAFETY: the row's gates are written as the row is (`DirectFace::init_at`).
        let as_rx = |rx| RowRx::of(rx, unsafe { face.common.place().as_ref() });
        // SAFETY: the sink hands what is left whenever it is asked (`DirectSink::hand_asked`); the
        // walk asks it after the take that left a Query (`FaceRead`'s run), before the link is asked
        // for more, and the row's read slot, held for the walk, keeps the link and its buffer from
        // every other reader and from their end, and the row's room from every other walk.
        #[cfg(feature = "queryable")]
        let mut asked = unsafe { AskPlace::after_take(face.body.ask_room()) };
        #[cfg(not(feature = "router"))]
        {
            read.walk_beside(input, pass.now_ms, as_rx, |records| {
                self.hand_of(
                    #[cfg(any(
                        feature = "queryable",
                        feature = "interest-answer",
                        wz_place_waits
                    ))]
                    face,
                    records,
                    #[cfg(feature = "query")]
                    pass.now_us,
                    #[cfg(feature = "queryable")]
                    Some(&mut asked),
                    #[cfg(feature = "threads")]
                    held,
                )
            })
        }
        #[cfg(feature = "router")]
        {
            read.walk_beside_through(
                input,
                pass.now_ms,
                as_rx,
                |records| {
                    self.hand_of(
                        #[cfg(any(
                            feature = "queryable",
                            feature = "interest-answer",
                            wz_place_waits
                        ))]
                        face,
                        records,
                        #[cfg(feature = "query")]
                        pass.now_us,
                        #[cfg(feature = "queryable")]
                        Some(&mut asked),
                        held,
                    )
                },
                |hand, step| match router {
                    Some(router) => wz_router_core::router_inbound::RouterInbound::read_unit(
                        router,
                        Self::router_face_id(face),
                        hand,
                        step,
                    ),
                    None => step(hand),
                },
            )
        }
    }

    /// Hand the Requests the reader kept for `face`'s link (`DirectSink::hand_kept`) by a hand of
    /// its own, its read slot held as `slot`.
    // Out of line: the hand of each kept Request lies in this frame, apart from the turn's, which
    // every record of the link's input is handed under.
    #[cfg(wz_owes_answers)]
    #[inline(never)]
    fn hand_kept_of(&self, face: &DirectFace<L, C, Abi>, slot: &mut RowRead<L, C, Abi>) {
        if let RowRecords::Link(records) = slot.beside_mut() {
            // SAFETY: the sink hands what is left whenever it is asked (`DirectSink::hand_asked`),
            // and the row's read slot, held as `slot`, keeps its room from every other walk.
            #[cfg(feature = "queryable")]
            let mut asked = unsafe { AskPlace::under_walk(face.body.ask_room()) };
            DirectSink::link(
                self,
                face,
                records,
                #[cfg(feature = "query")]
                0,
                #[cfg(feature = "queryable")]
                Some(&mut asked),
                #[cfg(feature = "threads")]
                None,
            )
            .hand_kept();
        }
    }

    /// The hand of a walk of the link's row whose records beside its receive are `records`
    /// (`Self::walk_read`), holding `held`, the session's lock the walk is made under where it
    /// holds one. `None` where the row holds no link's records: a group's hand is made with its
    /// reads (`Self::step_group`).
    #[inline(always)]
    fn hand_of<'a>(
        &'a self,
        #[cfg(any(feature = "queryable", feature = "interest-answer", wz_place_waits))]
        face: &'a DirectFace<L, C, Abi>,
        records: &'a mut RowRecords<L, C, Abi>,
        #[cfg(feature = "query")] read_us: u64,
        #[cfg(feature = "queryable")] asked: Option<&'a mut AskPlace>,
        #[cfg(feature = "threads")] held: Option<super::CoreGuard<'a, L, C, Abi>>,
    ) -> Option<DirectSink<'a, L, C, Abi>> {
        match records {
            RowRecords::Link(records) => Some(DirectSink::link(
                self,
                #[cfg(any(feature = "queryable", feature = "interest-answer", wz_place_waits))]
                face,
                records,
                #[cfg(feature = "query")]
                read_us,
                #[cfg(feature = "queryable")]
                asked,
                #[cfg(feature = "threads")]
                held,
            )),
            #[cfg(feature = "group")]
            RowRecords::Group(_) => None,
            RowRecords::Empty => None,
        }
    }

    /// Step the pump with nothing of the session held: the units of input its link holds, the
    /// Router lent for them, with its own bookkeeping after the first of them when it is due or
    /// owes what was asked of it from outside, so its lease is judged after what its peer sent
    /// last. A step that took nothing serves the pump, which tells its session of a link that is
    /// gone. Whether the turn owes the face's life a look in the same read (`Self::row_turn`): the
    /// step ended the pump or moved the link's session, an event of that life, or the row is owed
    /// one no wait brings (`Self::look_unwaited`). The link's send
    /// part is not held for the step: a send a callback of a record makes inside it, or another
    /// thread makes meanwhile, holds that part itself. Nothing is stepped while no pump is written.
    ///
    /// The Router's chains are the pump's own timer: their earliest deadline is part of the due
    /// the walk answers, and a walk at or past it ends the chains past theirs first, as a step of
    /// the transport sweeps its chains before it reads (`UnicastTransport::begin_input`). A pass
    /// between two fragments of one message then reads the face as it reads any other batch, with
    /// no look at the face's life for the chain the first fragment staged. The walk is `Due` where
    /// the face's time came (`due`, `Self::step_due`) or something was asked of its session from
    /// outside, `Resume` otherwise, the row's Router lent to the receive for each unit it takes
    /// (`LinkRx`).
    fn walk(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        pass: &QuietPass<'_>,
        due: bool,
        took: &mut Took,
    ) -> bool {
        let now_ms = pass.now_ms;
        // Read before the step, which writes what the link owes its stack beside the sends.
        #[cfg(wz_runtime_link_owes)]
        let mark = face.site.facts().write_mark();
        #[cfg(all(feature = "router", wz_runtime_link_owes))]
        let owed_write = face.site.facts().owes_write();
        if pump_of(slot).is_none() {
            cold_path();
            return Self::look_unwaited(face);
        }
        // A word to be read anew reads as due at once (`wait_due_ms`), which this step reads.
        #[cfg(all(test, any(feature = "listen", feature = "group")))]
        if wz_session_core::due_word::wait_due_ms(&face.words.due_word.0) == 0 {
            self.takes.rearms_read.fetch_add(1, Ordering::Relaxed);
        }
        // The face's word is read once before its input: what it owes is served first, a debt its
        // service leaves setting its bit again, and a face that owes nothing is asked no more.
        let debts = face.words.owes.word();
        #[cfg(feature = "interest-answer")]
        debug_assert_eq!(
            debts.answer_owed(),
            records_of(slot).is_some_and(|records| records.owed_answer.owes()),
            "a row's word says whether its read owes the rest of an Interest's answer"
        );
        let served = if debts.serves() {
            cold_path();
            self.serve_debts(face, slot, pass, debts)
        } else {
            DebtsServed::NONE
        };
        // What was asked of the session from outside its loop has its link's due read at once, which
        // `due` read where the row's word is read; elsewhere the session is asked.
        let input = if due
            || served.asked
            || (ASKS_OUT_OF_BAND && pump_of(slot).is_some_and(|pump| pump.owes_out_of_band()))
        {
            ReadInput::Due
        } else {
            ReadInput::Resume
        };
        // A face the router does not read now has its own time served and nothing of its input
        // taken: what it holds waits for the router to let it go.
        #[cfg(feature = "router")]
        let gated = face.words.gated.load(Ordering::Acquire);
        #[cfg(not(feature = "router"))]
        let gated = false;
        // A served link reads nothing, so a stack that learns its room only as it is polled (lwIP's)
        // is polled by the link's own wait for room alone (`StreamFlow::service_within`).
        let input = match (gated, served.stopped, input) {
            (false, false, input) => ThroughInput::Walk(input),
            (true, _, ReadInput::Due) | (false, true, _) => {
                cold_path();
                ThroughInput::Serve
            }
            (true, _, _) => {
                cold_path();
                return Self::look_unwaited(face);
            }
        };
        // A step that is not due reads none of its link's deadlines, so a move of its session
        // stands in the due after it.
        let undue = matches!(input, ThroughInput::Walk(ReadInput::Resume));
        // The Requests kept while the link owed go before any its input holds, once it owes none.
        #[cfg(wz_owes_answers)]
        if served.hands_kept {
            cold_path();
            self.hand_kept_of(face, slot);
        }
        // Taken before the link is read, so what is sorted for it from here on is told anew. A face
        // its router does not read keeps it for the step that does.
        #[cfg(feature = "udp-listen")]
        if !gated {
            face.site.facts().take_sorted();
        }
        let read = slot;
        // The chain buffers free before the step, which a step that gives one back moves: the
        // faces that wait for one are told so (`Self::buffer_back`).
        #[cfg(all(
            feature = "reassembly-router",
            any(feature = "listen", feature = "group")
        ))]
        let room = read.rx().chain_room();
        read.rx_mut().sweep_chains(now_ms);
        let before = read.taken();
        // In the form whose values are all kept by the session's lock the step is made under it,
        // taken before the link's input is read and let go of only while a record is handed out
        // (`DirectSink`), as zenoh-pico's read task reads under its executor's lock; elsewhere the
        // read slot and the faces' own locks keep what the step reaches, and nothing of the
        // session is held.
        #[cfg(wz_one_lock)]
        let held = Some(self.lock());
        #[cfg(all(feature = "threads", not(wz_one_lock)))]
        let held = None;
        // A link the engine's router holds is read through the router's read of its face.
        #[cfg(feature = "router")]
        let router = self
            .router()
            .filter(|_| face.words.routed.load(Ordering::Relaxed));
        let Some(walked) = self.walk_read(
            face,
            read,
            input,
            pass,
            #[cfg(feature = "threads")]
            held,
            #[cfg(feature = "router")]
            router,
        ) else {
            cold_path();
            return Self::look_unwaited(face);
        };
        // What the step wrote of what its links owed may have freed the room a Final left in its
        // row, or a reply the reader held, lacked, and the step's records may have left some: sent
        // now, nothing of the session held, before the link's facts are told whether it still owes.
        #[cfg(wz_owes_answers)]
        self.send_answers_owed();
        // What the face owes after its input, and whether its link's session was asked to end, read
        // once: what is told or asked past this stands in the word for the read's next step.
        let debts = face.words.owes.word();
        let taken = read.taken().wrapping_sub(before);
        // What the step came to: the link's flow is read only where it took nothing.
        took.and(Took::of_step(taken, || carries_datagrams(read)));
        #[cfg(test)]
        self.takes.pump_reads.fetch_add(taken, Ordering::Relaxed);
        let chains_ms = read.rx().chains_due_ms();
        // SAFETY: the records are held exactly while the pump is written in its place, and the
        // walk, which they were handed to, leaves them held.
        let pump = unsafe { LinkRx::link_mut(&mut read.rx_mut().held) };
        // A standing link's own due is its row's word, which each wait and each step reads beside
        // the pump's (`Self::row_due_us`, `Self::step_owed`): the pump's holds what the word does
        // not, the chains and what the link owes, and a peer certificate's end, which the session
        // keeps. Any other link is due as its session says.
        let in_word = cfg!(any(feature = "listen", feature = "group"))
            && !cfg!(feature = "link-expiry")
            && pump.is_established();
        // A word the step left to be read anew is read here: the next read of the row may be a step
        // with no wait before it (`Self::turn_sorted`), and a wait leaves the word of a row whose
        // slot is held to the step that holds it (`DirectFace::read_word`).
        #[cfg(any(feature = "listen", feature = "group"))]
        let anew = wz_session_core::due_word::wait_due_ms(&face.words.due_word.0)
            == wz_session_core::due_word::DUE_READ_ANEW;
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let anew = true;
        let own_ms = if in_word && !anew {
            None
        } else {
            cold_path();
            pump.due_ms(now_ms)
        };
        let due_ms = own_ms
            .filter(|_| !in_word)
            .map_or(chains_ms, |due_ms| due_ms.min(chains_ms));
        // Where a row's due word bounds the waits beside its pump, the instant the link's clock
        // reaches the due, on the epoch its milliseconds count from, as the word is read
        // (`DirectFace::word_due_us`): counted from the step's reading it would lie up to a
        // millisecond past the word's, and each wait the word ends before it would find the pump
        // not due and turn the row for nothing. The dial role's face alone keeps no word a wait
        // reads, and its pump's due counts from the step's reading.
        #[cfg(any(feature = "listen", feature = "group"))]
        let due_us = if due_ms == u64::MAX {
            u64::MAX
        } else {
            cold_path();
            self.epoch_us.saturating_add(due_ms.saturating_mul(1000))
        };
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let due_us = if due_ms == u64::MAX {
            u64::MAX
        } else {
            pass.now_us
                .saturating_add(due_ms.saturating_sub(now_ms).saturating_mul(1000))
        };
        // A send made in the walk past its wait may have asked the session for its close, which the
        // walk's next service raises: the link's due says so, and where links are several a
        // transport deleted on another link is told by the session alone.
        let due_us = if cfg!(feature = "transport-multilink") && pump.owes_out_of_band() {
            pass.now_us
        } else {
            due_us
        };
        // What the face owes still says what its link is waited on for, and by when.
        let left = if debts.serves() {
            cold_path();
            self.debts_left(face, read, pass, debts)
        } else {
            DebtsLeft::NONE
        };
        let due_us = due_us.min(left.due_us);
        // A step that ended the pump or moved the link's session tells the life an event, which the
        // turn looks at after the step (`Self::row_turn`).
        let told = face.tell_facts(
            read,
            #[cfg(wz_runtime_link_owes)]
            mark,
            walked == Walked::Held,
            &left,
            // A step of the link's machine that moved its session has its due read anew
            // (`wz_session_core::drive::step_session`), and the walk alone steps it: a step that
            // read none of the deadlines and leaves the due as held moved nothing.
            undue && in_word && !anew && !debts.serves(),
        );
        // A step that reads the session tells facts, those of an established link among them.
        #[cfg(test)]
        if told != ReadTurn::default() {
            self.takes.sessions_read.fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(all(
            feature = "reassembly-router",
            any(feature = "listen", feature = "group")
        ))]
        if read.rx().chain_room() > room {
            cold_path();
            self.buffer_back();
        }
        // A step that took a new source off a socket its link shares with a port leaves the port
        // naming no wait (`LinkListener::input_wait`), while the entries the reader's wait keeps
        // still name its socket, whose datagram is gone: the next wait puts them anew, so the port
        // is asked at each step until it takes the source.
        #[cfg(all(wz_leaders, feature = "udp-listen"))]
        if told.is_change() && told.begins_buffer_wait() {
            self.waits_moved.store(true, Ordering::Release);
        }
        // A link of this engine makes room as its read writes what it owed its stack, which the
        // link tells no watcher of: a link the router holds is told the router as its room.
        #[cfg(all(feature = "router", wz_runtime_link_owes))]
        if router.is_some() && owed_write && !face.site.facts().owes_write() {
            self.owe_router_room();
        }
        // The router may hold back what the face's walk fed it: the face is not read again until
        // it is let go.
        #[cfg(feature = "router")]
        if router.is_some() && !gated {
            self.gate_face(face);
        }
        let ended = walked == Walked::Ended;
        if ended {
            cold_path();
            face.words.owes.end_link();
        }
        self.arm_pump(face, due_us);
        ended || told.moves_link() || debts.link_over() || Self::placing_left(face)
    }

    /// Serve what `face` owes before its input is read, its word `debts` read once by the walk
    /// (`Self::walk`), and what of it holds the read back. A link that owes answers it had no room for
    /// is sent them first. Its input is read whether it still owes or not, so its peer's stream
    /// drains and the peer finds room for what it owes in turn; the Requests read meanwhile are kept
    /// (`DirectSink::keep_request`) and the face is waited on for its input and its room
    /// (`Self::face_owes`). A link that owes none ends its wait, so the next it owes waits its own.
    fn serve_debts(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        pass: &QuietPass<'_>,
        debts: owed::Debts,
    ) -> DebtsServed {
        #[cfg(not(any(wz_owes_answers, feature = "interest-answer")))]
        let _ = (face, &slot, debts);
        #[cfg(not(wz_owes_answers))]
        let _ = pass;
        #[cfg(wz_owes_answers)]
        let owes = debts.owes() && {
            let _ = face.mark_owed(pass.now_us, self.owed_wait_on(slot));
            self.send_answers_owed();
            face.words.owes.owes()
        };
        #[cfg(wz_owes_answers)]
        if !owes {
            face.end_owed_wait();
        }
        // A face owed changes of the declarations its link had no room for is written them before
        // its input is read, so nothing it answers overtakes what they declare.
        #[cfg(not(wz_told_at_once))]
        if debts.told() {
            #[cfg(wz_plans)]
            let _ = self.write_told_of(face.words.row, false, None);
            #[cfg(not(wz_plans))]
            self.write_told();
        }
        // So is the rest of an Interest's answer its link had no room for; while any is left and
        // no other Interest could be kept owed beside it, the read stops before its next record
        // (`DirectSink::takes_another`).
        #[cfg(feature = "interest-answer")]
        let stopped = debts.answer_owed() && self.resume_answer_owed(face, slot);
        #[cfg(not(feature = "interest-answer"))]
        let stopped = false;
        // A link whose read stops for room has its time served alone, nothing of its input taken,
        // and is told so, so its wait is for its room (`Session::reads_stop_for_room`).
        #[cfg(wz_owes_answers)]
        let stopped = stopped || (owes && self.reads_stop_for_room(face.words.owes.word()));
        DebtsServed {
            stopped,
            // A send past its wait may have asked the session for its close
            // (`SessionLinkActions::settle_blocking_expiry`), which its service raises.
            asked: pump_of(slot).is_some_and(|pump| pump.owes_out_of_band()),
            #[cfg(wz_owes_answers)]
            hands_kept: !owes && debts.keeps_requests(),
        }
    }

    /// What `face` owes still after its input was read by the row `read`, its word `debts` read once
    /// after it (`Self::walk`): what its link is waited on for, and when it is due for it. A link that
    /// owes answers is waited on for its room as well as its input, and is due again once its wait
    /// for room is spent, for what it owes to be settled by the session's expiry policy
    /// (`Self::send_answers_owed`); one that owes none ends its wait, and has the Requests kept
    /// while it owed handed at once.
    fn debts_left(
        &self,
        face: &DirectFace<L, C, Abi>,
        read: &RowRead<L, C, Abi>,
        pass: &QuietPass<'_>,
        debts: owed::Debts,
    ) -> DebtsLeft {
        let left = DebtsLeft::NONE;
        #[cfg(not(wz_owes_answers))]
        let _ = (face, pass);
        #[cfg(not(any(wz_owes_answers, feature = "interest-answer")))]
        let _ = read;
        #[cfg(not(any(wz_owes_answers, feature = "interest-answer", not(wz_told_at_once))))]
        let _ = debts;
        #[cfg(wz_owes_answers)]
        let left = if debts.owes() {
            DebtsLeft {
                waits_room: true,
                stopped: self.reads_stop_for_room(debts),
                due_us: face.mark_owed(pass.now_us, self.owed_wait_on(read)),
                #[cfg(wz_place_waits)]
                waits_holder: false,
            }
        } else {
            if debts.waits_room() {
                face.end_owed_wait();
            }
            DebtsLeft {
                due_us: if debts.keeps_requests() {
                    pass.now_us
                } else {
                    u64::MAX
                },
                ..left
            }
        };
        // A face still owed changes of the declarations is waited on for its room as well.
        #[cfg(not(wz_told_at_once))]
        let left = DebtsLeft {
            waits_room: left.waits_room || debts.told(),
            ..left
        };
        // An Interest the step read may have left the rest of its answer owed, and the Interests
        // read after it may fill the rows they are kept owed in: waited on for its room alone then.
        #[cfg(feature = "interest-answer")]
        let left = if debts.answer_owed() {
            DebtsLeft {
                waits_room: true,
                stopped: left.stopped
                    || records_of(read).is_some_and(|records| records.owed_answer.stops()),
                ..left
            }
        } else {
            left
        };
        #[cfg(wz_place_waits)]
        let left = DebtsLeft {
            waits_holder: left.waits_room && self.waits_holder(face),
            ..left
        };
        left
    }

    /// Whether what `face` owes still waits for another send and not for its link's room: that
    /// send holds the face's place now, or the session's send lock the place is taken under, and
    /// wakes the read as it lets go. A wait for room would end at once on a link that
    /// has some, and the read would turn again without sleeping until the holder ran, which under
    /// a scheduler of fixed priorities it may never do beside a read above it. Asked as the walk
    /// ends, for every debt at once: a try the walk made before it may have found another holder,
    /// or none. Where the faces share the send lock its holder alone has their places, so the lock
    /// is what is asked: a try of the place with the lock let go of would have an operation that
    /// took it meanwhile find the place held (`found_held`).
    #[cfg(wz_place_waits)]
    fn waits_holder(&self, face: &DirectFace<L, C, Abi>) -> bool {
        #[cfg(all(wz_send_lock, not(wz_in_place)))]
        {
            let _ = face;
            self.try_send_for_read().is_none()
        }
        #[cfg(not(all(wz_send_lock, not(wz_in_place))))]
        face.site.tell_reader_if_held()
    }

    /// A face's step gave a chain buffer back: each face whose read told it waits for one is
    /// marked to be read at once (`SiteFacts::buffer_back`), so a step's report is due at once and
    /// a read's wait ends for it, whichever face the pass read first. The faces' words are marked,
    /// none of them stepped: the read that comes next steps them.
    #[cfg(all(
        feature = "reassembly-router",
        any(feature = "listen", feature = "group")
    ))]
    fn buffer_back(&self) {
        for face in self.direct.walked() {
            face.site.facts().buffer_back();
        }
    }

    /// Go on with the rest of the answer to a peer's Interest the link `slot` reads had no room
    /// for (`DirectSink::resume_answer`), with nothing of the session held: whether its read stops
    /// before its input, some being left and no other Interest able to be kept owed beside it
    /// (`OwedAnswers::stops`). Asked where the row's word says an answer is owed
    /// (`owed::Debts::answer_owed`).
    #[cfg(feature = "interest-answer")]
    fn resume_answer_owed(
        &self,
        face: &DirectFace<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
    ) -> bool {
        let RowRecords::Link(records) = slot.beside_mut() else {
            return false;
        };
        DirectSink::link(
            self,
            face,
            records,
            #[cfg(feature = "query")]
            0,
            #[cfg(feature = "queryable")]
            None,
            #[cfg(feature = "threads")]
            None,
        )
        .resume_answer();
        slot.beside()
            .link()
            .is_some_and(|records| records.owed_answer.stops())
    }

    /// How many faces' peers told of a queryable a query on `keyexpr` meets: what a test waits for
    /// before a get that is asked of the peers that may answer it alone (`get-asks-answerers`).
    // Read by the listening tests alone (`tests::listen`, `tests::listen_host`), which this names.
    #[cfg(all(test, feature = "std", wz_host_listen_tests))]
    pub(crate) fn peers_answering(&self, keyexpr: &str) -> usize {
        let core = self.lock();
        core.0
            .faces
            .placed()
            .filter_map(|(at, _)| core.0.faces.face(at))
            .filter(|face| {
                let told = face.row.peer.remote_queryables();
                told.answers_query(keyexpr, false)
            })
            .count()
    }

    /// Whether the face at place `at` is owed changes of the declarations its link had no room
    /// for (`DirectFace::owes_told`), read with no lock.
    ///
    /// Its readers: a plan's write (`wz_plans`) and the test that holds the reads by face to the
    /// reads by place. A send under the send lock reads it off the face it holds
    /// (`DirectFace::owes_told`), a get's request waits for none of it (`SendTo::to_face`), and a
    /// build of face places with no plans (no `threads`) has none of them.
    #[cfg(all(not(wz_told_at_once), any(wz_plans, all(test, feature = "std"))))]
    pub(crate) fn told_owes(&self, at: usize) -> bool {
        self.direct.get(at).is_some_and(DirectFace::owes_told)
    }

    /// Whether no face may be owed anything, as the tables' marks say: what a take asks before it
    /// writes the faces what they are owed and notes them (`Self::note_owing`). No face's word
    /// says it owes then, as each write of the marks is noted on the faces before the session's
    /// lock is let go of.
    #[cfg(not(wz_told_at_once))]
    #[inline(always)]
    pub(super) fn owes_no_face(&self, core: &mut EngineState<L, C, Abi>) -> bool {
        let none = tables(&core.app).owes_no_face();
        #[cfg(test)]
        assert!(
            !none
                || core.owing_faces().is_empty()
                    && (0..self.direct.len())
                        .filter_map(|at| self.direct.get(at))
                        .all(|face| !DirectRow::owes_told(face)),
            "a face is owed what its mark does not name, or its word says it owes"
        );
        none
    }

    /// Note on each face, in its word, whether it is owed changes of the declarations still,
    /// after a take that wrote what its link had room for (`Replays::owing_faces`): the one
    /// writer of that bit (`owed::OwesMark::tell_told`), under the session's lock, after the
    /// tables were written. A face found owing anew has its read due, which writes what it owes
    /// once its link has room; one whose write ended with nothing owed is noted so here. The sends
    /// of a face owed a topology list are held at its link (`SessionLinkActions::hold_sends`), so
    /// a message no take of the session decides behind the list, as a put, does not overtake it.
    /// The faces left owing.
    #[cfg(not(wz_told_at_once))]
    pub(super) fn note_owing(&self, core: &mut EngineState<L, C, Abi>) -> super::ToldFaces {
        let owing = core.owing_faces();
        let mut now_us = None;
        for (at, face) in self.direct.slots().enumerate() {
            let Some(face) = face else {
                continue;
            };
            if face.words.owes.tell_told(owing.has(at)) {
                #[cfg(test)]
                self.takes.told_wakes.fetch_add(1, Ordering::Relaxed);
                let now_us = *now_us.get_or_insert_with(|| core.now_us());
                self.arm_pump_earlier(face, now_us);
            }
            #[cfg(feature = "gossip")]
            if core
                .faces
                .face(at)
                .is_some_and(|place| wz_runtime_coop::faces::LinkWire::wire(&place.link).is_some())
            {
                // SAFETY: the session's record of the face holds its link's wire, which the record
                // lets go of under the session's lock, held here, before the row's link is dropped
                // (`DirectFace::drop_recorded_link`).
                unsafe { face.placed_actions() }.hold_sends(super::gossip::owes_list_at(core, at));
            }
        }
        owing
    }

    /// Write the face at place `at` what it is owed of the declarations, under its own send place
    /// and then the session's lock, as a plan's leg is written, each change asked for room once
    /// (`Self::tell_owed_on`). A place another send holds is waited for where `wait` says so, and
    /// otherwise left to that send, which writes the face what it is owed before its own leg
    /// (`Self::write_leg_on`): what the read of a face does, looking again at its next turn, so no
    /// read waits on a send. A face another send's wait for its room stands on is passed over, as a
    /// leg passes it (`Self::passes_over`): the room the link makes is that send's, and the face's
    /// read, made due when it was left owing, writes it after. An operation's write, the one that
    /// waits, is told where the place holds no link (`Self::wrote_off_link`). What is owed still
    /// stands in the face's word, which the walk's end reads with whether a holder is to be waited
    /// for (`Self::waits_holder`). Whether the link refused `whole`, the declaration the operation
    /// fails whole, which is the operation's to take back.
    #[cfg(wz_plans)]
    #[inline(never)]
    pub(super) fn write_told_of(&self, at: usize, wait: bool, whole: Option<DeclaredRow>) -> bool {
        let Some(face) = self.direct.get(at) else {
            return false;
        };
        let mut refused = false;
        let step = |actions: &LinkHandle<C, SinkOf<L>>| {
            // Every send that waits for the face's room waits behind the topology list it is owed.
            #[cfg(feature = "gossip")]
            let first = actions.sends_held();
            #[cfg(not(feature = "gossip"))]
            let first = false;
            if first || !self.passes_over(at, None, || false) {
                refused = self.tell_owed_on(at, actions, whole).whole_refused;
            }
        };
        let off_link = if wait {
            face.lend_actions(step).is_none()
        } else {
            matches!(face.try_lend_actions(step), Lend::Empty)
        };
        if off_link && wait {
            self.wrote_off_link();
        }
        refused
    }

    /// Tell each face whose place is free the rows of `made` an operation declares
    /// (`Replays::tell_made_faces`), under the take it decided in. A face whose place another send
    /// holds, or whose room another waits for (`Self::passes_over`), is left owing them. Whether a
    /// link refused the declaration the operation fails whole.
    #[cfg(wz_plans)]
    #[inline(always)]
    fn write_made(
        &self,
        core: &mut EngineState<L, C, Abi>,
        made: &mut super::replay::Made,
    ) -> bool {
        core.tell_made_faces(made, |core, at, made| {
            let write = |actions: &LinkHandle<C, SinkOf<L>>| {
                (!self.passes_over(at, None, || false))
                    .then(|| core.tell_made(at, made, &super::replay::Reach::Lent(actions)))
            };
            match self.direct.get(at)?.try_lend_actions(write) {
                Lend::Lent(wrote) => wrote,
                // The place is tried again for what it is owed, and told off its link there.
                Lend::Held | Lend::Empty => None,
            }
        })
    }

    /// An operation's write to the face it decided for found the face's place holding no link:
    /// the link went between the decision and the write, and nothing was written.
    #[cfg(any(wz_plans, wz_request_places))]
    #[inline(always)]
    pub(super) fn wrote_off_link(&self) {
        #[cfg(test)]
        self.takes.writes_off_link.fetch_add(1, Ordering::Relaxed);
    }

    /// Write each face whose place is free what an operation left it owed of the declarations,
    /// under the take it decided in (`Self::finish_plan`), as
    /// `Self::write_told_of` writes one under a take of its own: the places are tried alone, since
    /// another thread may wait for the session's lock inside one. The faces whose place another
    /// send holds, and those owed a topology list, which are written once the take is let go of, and
    /// whether a link refused `whole`, the declaration the operation fails whole.
    #[cfg(wz_plans)]
    #[inline(never)]
    fn write_told_decided(
        &self,
        core: &mut EngineState<L, C, Abi>,
        whole: Option<DeclaredRow>,
    ) -> (super::ToldFaces, bool) {
        #[cfg(test)]
        self.takes.owed_walks.fetch_add(1, Ordering::Relaxed);
        let mut waits = super::ToldFaces::NONE;
        let mut refused = false;
        for at in core.owing_faces().places() {
            // A list is written in the order of the faces (`Self::tell_older_lists`), which a place
            // another send holds may stop here.
            #[cfg(feature = "gossip")]
            if super::gossip::owes_list_at(core, at) {
                waits.set(at);
                continue;
            }
            let Some(face) = self.direct.get(at) else {
                continue;
            };
            let write = |actions: &LinkHandle<C, SinkOf<L>>| {
                if self.passes_over(at, None, || false) {
                    return;
                }
                let reach = super::replay::Reach::Lent(actions);
                refused |= core.tell_owed(at, None, &reach, whole).whole_refused;
            };
            match face.try_lend_actions(write) {
                Lend::Held => {
                    waits.set(at);
                }
                Lend::Empty => self.wrote_off_link(),
                Lend::Lent(()) => {}
            }
        }
        (waits, refused)
    }

    /// Write every face what it is owed of the declarations, under one take, each change asked for
    /// room once (`Self::tell_faces_owed`): what the read of a face left owing writes.
    #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
    #[inline(never)]
    pub(super) fn write_told(&self) {
        let _ = self.live_on_link(|core, tx| {
            let _ = self.tell_faces_owed(core, &mut Legs::now(tx, None));
        });
    }

    /// Write the face at place `at` alone what it is owed of the declarations, as
    /// `Self::write_told` writes every face.
    #[cfg(all(feature = "gossip", not(wz_plans), not(wz_told_at_once)))]
    pub(super) fn write_told_at(&self, at: usize) {
        let _ = self.live_on_link(|core, tx| {
            let reach = super::replay::Reach::Held { tx, waits: false };
            let _ = core.tell_owed(at, None, &reach, None);
            let _ = self.note_owing(core);
        });
    }

    /// Mark the face at place `at` as owed a Final left in its query's row, after it was left
    /// there (`owed::OwedAnswers::mark_row`): what a turn of an answer that left one does.
    #[cfg(wz_owes_answers)]
    pub(super) fn mark_row_at(&self, at: usize) {
        if let Some(face) = self.direct.get(at) {
            self.answers_owed.mark_row(&face.words.owes);
        }
    }

    /// Whether the read of the link at place `at` owes it answers it had no room for
    /// (`owed::OwesMark::owes`), for a send that names the face by its place alone.
    #[cfg(all(wz_owes_answers, any(wz_behind_waiters, all(test, feature = "std"))))]
    pub(super) fn face_owes(&self, at: usize) -> bool {
        self.direct
            .get(at)
            .is_some_and(|face| face.words.owes.owes())
    }

    /// How long what the link read by `read` owes waits for its room: the link's own wait, within
    /// what the lease its peer holds it for leaves its KeepAlive
    /// (`SessionLinkActions::blocking_wait_us`), else the session's.
    #[cfg(wz_owes_answers)]
    fn owed_wait_on(&self, read: &RowRead<L, C, Abi>) -> u64 {
        records_of(read).map_or(self.owed_wait_us, |records| {
            records.actions.blocking_wait_us()
        })
    }

    /// Whether the read of a link whose face owes `debts` stops before its next record, the
    /// record left in the stream (docs/design/reader-stops-for-room.md, section "The read stops
    /// past a batch"): the link owes answers it had no room for, and the Requests the reader keeps
    /// while links owe take more than a batch (`parked::KeptRequests::takes_another`), the
    /// Final of a Request refused there waits in the face's mark (`owed::Debts::holds_final`), or the
    /// Request it came to is too long to keep (`owed::Debts::leaves_long`). So
    /// no Request is refused for want of room among those kept, and a link's read keeps one
    /// refused Final at a time (`owed::REFUSED_FINALS`). The read goes on once the link owes nothing, or the kept
    /// Requests are let go of; two sessions that stop each other's read so are left to the expiry
    /// of their wait for room (`DirectFace::owed_spent`). A session of datagram links alone keeps
    /// no Request, so its read stops as soon as the link owes.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    fn reads_stop_for_room(&self, debts: owed::Debts) -> bool {
        if !debts.owes() {
            return false;
        }
        cold_path();
        debts.holds_final() || debts.leaves_long() || self.keeps_no_other_request()
    }

    /// Whether no other Request could be kept beside those kept while their links owe
    /// (`Self::reads_stop_for_room`). Out of line: asked of a link that owes alone.
    #[cfg(wz_owes_answers)]
    #[inline(never)]
    fn keeps_no_other_request(&self) -> bool {
        !self
            .requests_kept
            .takes_another(|at, link| self.holds_link(at, link))
    }

    /// Whether place `at` holds the link whose generation is `link` (`FaceGate::link`).
    #[cfg(wz_owes_answers)]
    fn holds_link(&self, at: usize, link: u16) -> bool {
        self.direct
            .get(at)
            .is_some_and(|face| face.words.gate.link() == link)
    }

    /// The first place from `from` on that is owed what the reader left unsent there, in the order
    /// of the places: a face that owes its link a held reply, a refused Request's Final or a Final
    /// left in its query's row, the faces' marks walked (`owed::OwesMark`) only while one is
    /// marked.
    #[cfg(wz_owes_answers)]
    fn next_owed_place(&self, from: usize) -> Option<usize> {
        if !self.answers_owed.owing_any() {
            return None;
        }
        self.direct
            .slots()
            .enumerate()
            .skip(from)
            .find(|(_, face)| face.is_some_and(|face| face.words.owes.owes()))
            .map(|(at, _)| at)
    }

    /// Send what the session's reader owes its links (`face_owes`), place by place
    /// (`Self::send_owed_at`). Made with nothing of the session held: after each Request a read
    /// hands out, at a walk's start and end, and at a look: one load where nothing is owed, as
    /// most of them find.
    #[cfg(wz_owes_answers)]
    #[inline(always)]
    pub(super) fn send_answers_owed(&self) {
        if self.answers_owed.owing_any() {
            cold_path();
            self.send_owed_places();
        }
    }

    /// Send what each place is owed (`Self::send_answers_owed`). Out of line: one body for all its
    /// callers, whose frame no walk that owes nothing makes.
    #[cfg(wz_owes_answers)]
    #[inline(never)]
    fn send_owed_places(&self) {
        let mut from = 0;
        while let Some(at) = self.next_owed_place(from) {
            self.send_owed_at(at);
            from = at.saturating_add(1);
        }
        #[cfg(feature = "replay-cache")]
        self.run_answered(None);
    }

    /// Send what place `at` is owed (`Self::write_owed`) under its face's send place, what is
    /// left of it marked on its face. A place whose link has no room keeps the rest; one whose wait for room is spent
    /// (`DirectFace::owed_since_us`) has each sent past its wait, which the session's expiry policy
    /// settles (`RoomAsk::Spent`), counted. What its place holds another session than its query
    /// came on for, or no link, is let go of and counted as dropped (`QueryPlane::note_stale`).
    /// Where another thread may hold them, the session's send lock and the face's send place are
    /// tried, never waited for, as a read makes this send: one found held is told to wake the
    /// session's reader as it lets go, and nothing is sent now (`Self::try_place_turn`,
    /// `FaceSite::tell_reader_or_next`).
    #[cfg(wz_owes_answers)]
    fn send_owed_at(&self, at: usize) {
        let none = |_: &wz_session_core::query_plane::UnsentFinal| Some(false);
        let Some(face) = self.direct.get(at) else {
            return;
        };
        let ask = if face.owed_spent() {
            RoomAsk::Spent
        } else {
            RoomAsk::Tries
        };
        #[cfg(test)]
        self.takes.owed_place_waits.fetch_add(1, Ordering::Relaxed);
        #[cfg(wz_place_waits)]
        let Some(turn) = self.try_place_turn() else {
            return;
        };
        #[cfg(not(wz_place_waits))]
        let turn = self.place_turn();
        let key = turn.key();
        #[cfg(wz_place_waits)]
        let mut send = match face.site.try_hold_send_under(key) {
            Lend::Lent(send) => Some(send),
            Lend::Empty => None,
            Lend::Held => {
                face.site.tell_reader_or_next();
                return;
            }
        };
        #[cfg(not(wz_place_waits))]
        let mut send = face.site.hold_send_under(key);
        // Taken with the place held and before its rows are read: a Final left in one after this
        // marks the face again, and one this send leaves is marked again below.
        let rows = self.answers_owed.take_row(&face.words.owes);
        let left = |all: bool| {
            if !all && rows {
                self.answers_owed.mark_row(&face.words.owes);
            }
        };
        let Some(RowSend { part }) = send.as_mut().and_then(|send| send.tx()) else {
            return left(self.write_owed(at, None, ask, ask, true, &none));
        };
        #[cfg(feature = "group")]
        let mut joined = None;
        let on = match part {
            RowTx::Link(session) => Some(OwedOn::Link(&session.actions)),
            #[cfg(feature = "group")]
            RowTx::Group(group) => {
                // What the group's read dropped for want of a slot is its congestion's drop.
                for _ in 0..face.words.owes.take_drops() {
                    group.count_reply_drop();
                }
                joined = Some(&*group);
                Some(OwedOn::Group(&*group))
            }
        };
        // Read under the face's place, which keeps the link it holds, or the group's join, with
        // nothing of the session's state held.
        let answers = |of: &wz_session_core::query_plane::UnsentFinal| {
            #[cfg(feature = "group")]
            if let Some(group) = joined {
                return Some(group.answers_unsent(of));
            }
            Some(face.answers_unsent(of))
        };
        left(self.write_owed(at, on, ask, ask, true, &answers))
    }

    /// Send `on` what place `at` is owed, the one writer of it, under the place's send place, which
    /// the caller holds: the replies held for it in the order they were held, then the Finals of
    /// the Requests refused there its face keeps (where `refused` asks for them), then each Final left
    /// in its query's row, so a Final leaves after its query's replies. It ends at the first one
    /// the link has no room for: whether everything left. `ask` is how a reply asks for room and
    /// `final_ask` how a Final does, on the share of the link's room kept for it
    /// (`send_final_reserved`), each sent past its wait counted. `answers` judges each before it
    /// is sent: sent (`true`), let go of and counted as dropped (`QueryPlane::note_stale`), or left
    /// to another writer, the walk ended there.
    #[cfg(wz_owes_answers)]
    #[inline(never)]
    pub(super) fn write_owed(
        &self,
        at: usize,
        on: Option<OwedOn<'_, L, C>>,
        ask: RoomAsk,
        final_ask: RoomAsk,
        refused: bool,
        answers: &dyn Fn(&wz_session_core::query_plane::UnsentFinal) -> Option<bool>,
    ) -> bool {
        let mark = self.direct.get(at).map(|face| &face.words.owes);
        let kept_by = mark.filter(|_| refused);
        // The next Final its row owes the place and whether its query fell short, once one was
        // read: read again with the last let go of.
        let mut next = None;
        loop {
            let reply = mark
                .filter(|mark| mark.holds_replies())
                .and_then(|mark| self.answers_owed.first_at(at).map(|of| (mark, of)));
            let kept = kept_by.and_then(owed::OwesMark::first_refused);
            // A refused query holds no row, so none of its is short.
            let owed = reply
                .map(|(_, of)| (of, false))
                .or(kept.map(|of| (of, false)))
                .or_else(|| {
                    next.take()
                        .unwrap_or_else(|| self.plane.with_holds(|holds| holds.owed_at_short(at)))
                });
            let Some((of, short)) = owed else {
                return true;
            };
            let Some(answered) = answers(&of) else {
                return false;
            };
            let on = on.as_ref().filter(|_| answered);
            let asked = if reply.is_some() { ask } else { final_ask };
            let sent = if let Some((mark, _)) = reply {
                let sent = self
                    .answers_owed
                    .send_first_at(at, mark, &of, |written, bytes| {
                        match on {
                            Some(OwedOn::Link(actions)) => {
                                send_owed(actions, written, bytes, asked)
                            }
                            // A group's replies are never held: one held for a place that holds a
                            // group now is another session's.
                            _ => owed::Sent::Gone,
                        }
                    });
                let Some(sent) = sent else {
                    continue;
                };
                sent
            } else {
                // A query short of a reply its program was told went is ended with no Final, so its
                // requester waits out its get rather than take the answer for whole.
                let sent = match on {
                    Some(_) if short => owed::Sent::Lost,
                    Some(OwedOn::Link(actions)) => {
                        sent_of(send_final_reserved(actions, of.rid(), of.qos(), asked))
                    }
                    #[cfg(feature = "group")]
                    Some(OwedOn::Group(group)) => sent_of(group.final_taken(of.rid(), of.qos())),
                    None => owed::Sent::Gone,
                };
                if sent != owed::Sent::NoRoom {
                    match kept_by.filter(|_| kept.is_some()) {
                        Some(mark) => self.answers_owed.pop_refused(mark),
                        None => {
                            next = Some(self.plane.with_holds(|holds| {
                                let _ = holds.final_left(&of);
                                holds.owed_at_short(at)
                            }));
                        }
                    }
                }
                sent
            };
            match sent {
                owed::Sent::NoRoom => return false,
                owed::Sent::Gone => self.plane.note_stale(),
                owed::Sent::Lost => {
                    self.plane.with_holds(|holds| holds.fall_short(&of));
                    if asked == RoomAsk::Spent {
                        self.answers_owed.count_expired();
                    }
                }
                owed::Sent::Took if asked == RoomAsk::Spent => self.answers_owed.count_expired(),
                owed::Sent::Took => {}
            }
        }
    }

    /// Hold the reply of `parts` to the query `to` names, behind what the reader holds for its
    /// place, or send it, over `actions`, its link's, for a reader that waits for no room (`reads`):
    /// refused as `ReplyError::NoRoom` where its link had no room and the store had no head or bytes
    /// left to hold it (`owed::OwedAnswers::hold`), and as `ReplyError::Unwritable` where its own
    /// bytes cannot be written and no Err stands in its place (`unwritable-reply`), nothing of it
    /// sent or held. A writer that waits for room is told to, its reply unsent, while a reply of its
    /// query is held, so the query's replies leave in the order they were made. Where no write after
    /// the take named how the link is asked for room, a cooperative link is asked once, as one that
    /// cannot wait (`SessionRuntime::LINKS_WAIT_FOR_ROOM`).
    #[cfg(wz_owes_answers)]
    pub(super) fn reply_behind_owed(
        &self,
        actions: &LinkActions<C, SinkOf<L>>,
        to: wz_session_core::query_plane::UnsentFinal,
        parts: &ReplyParts<'_>,
        reads: bool,
    ) -> Result<(), wz_session_core::query_sink::ReplyError> {
        use wz_session_core::query_sink::ReplyError;
        use wz_session_core::session_actions::SentReply;

        let owes = self.direct.get(to.place()).map(|face| &face.words.owes);
        let hold = |sent: SentReply| match owes {
            Some(owes) => self
                .answers_owed
                .hold(to, owes, |out| actions.write_reply_parts(parts, sent, out)),
            // A query whose place holds no face has no mark to hold a reply under.
            None => {
                self.answers_owed.count_unheld();
                Err(ReplyError::NoRoom)
            }
        };
        if let Some(owes) = owes.filter(|owes| owes.holds_replies()) {
            let (on, ask) = (OwedOn::Link(actions), actions.room_ask());
            let of_link =
                |of: &wz_session_core::query_plane::UnsentFinal| of.same_link(&to).then_some(true);
            let _ = self.write_owed(to.place(), Some(on), ask, RoomAsk::Tries, false, &of_link);
            if owes.holds_replies() && self.answers_owed.holds_for(&to) {
                if reads {
                    return hold(SentReply::Own);
                }
                actions.note_room_refused();
                return Ok(());
            }
        }
        // What went to the link is held: the reply, or the Err in the place of a reply whose own
        // bytes cannot be written. One neither of which went is held nowhere, and its caller is
        // told why.
        let sent = actions.send_reply_or_err(parts)?;
        // Read here, the refusal is the reply's own: a reader holds the reply and its write finds
        // none to write again; a writer that waits for room comes back with it.
        if reads && actions.take_room_refused() {
            hold(sent)
        } else {
            Ok(())
        }
    }

    /// Dispatch `event`, an event of the face `records` reads that is no record, under the hold
    /// `held`, whose caller hands out the gets it ended (`Self::end_held`).
    #[inline(always)]
    fn dispatch_records<X: RecordActions>(
        &self,
        held: &mut LiveCore<'_, L, C, Abi>,
        records: &RecordsLent<'_, X, Abi>,
        event: IterationEvent<'_, '_>,
    ) {
        records.dispatch(&mut held.0.hand(), event);
    }

    /// [`Self::dispatch_records`] for one Declare of the face `records` reads, lent where its
    /// frame lies: handed to the Declare's own entry into `core`, the state of the session held
    /// (`ControlParts::dispatch_declare_record`), which lends its peer token into `token`.
    #[inline(always)]
    fn dispatch_declare<X: RecordActions>(
        &self,
        core: &mut EngineState<L, C, Abi>,
        records: &RecordsLent<'_, X, Abi>,
        declare: LentDeclare<'_, '_, '_>,
        #[cfg(feature = "liveliness")] token: Option<&mut super::registry::TokenRoom>,
    ) {
        #[cfg(test)]
        self.takes.record_entries[RecordKind::Declare as usize].fetch_add(1, Ordering::Relaxed);
        #[cfg(feature = "tracing-spans")]
        let _demux = super::routing_spans::demux(&core.engine.transport.wire_zid);
        records.dispatch_record_by(&mut core.hand(), |hand, face| {
            hand.control().dispatch_declare_record(
                face,
                declare,
                #[cfg(feature = "liveliness")]
                token,
            );
        });
    }

    /// A step of the answers to the peer's Interests of the face `face` reads, answered through
    /// `answer`, under the hold `held` through the face's actions (`Dispatch::step_link_answer`):
    /// `read`, an Interest it read, lent where its frame lies, or, with none, the rest of the answer
    /// `owed` says is under way. What the face owes them after it is written in `owed`, where the
    /// face's records keep it. An Interest's FUTURE half is kept where the face's
    /// peer is a client of a session that asks its faces (`EngineHalf::asks_faces`). Where the
    /// session answers an id once while its answer is owed (`repeated-current-interest`), its
    /// CURRENT half is put off to the end of its frame (`Dispatch::owe_link_interest_once`,
    /// `DirectSink::answer_put_off`), or answered as it is read where no row could keep it owed. A
    /// group's Interest is answered through its row's send place (`Self::answer_member`), never
    /// here.
    #[cfg(feature = "interest-answer")]
    // Out of the record's dispatch, which a Push takes; where the answer is written under the face's
    // place, the body that tries it is out of it already and this is its one call.
    #[cfg_attr(not(wz_place_waits), inline(never))]
    #[cfg_attr(wz_place_waits, inline(always))]
    fn step_link_answer<X: RecordActions>(
        &self,
        held: &mut LiveCore<'_, L, C, Abi>,
        answer: &X,
        face: HeldFace,
        read: Option<&InPlaceRecord<'_, '_>>,
        owed: &mut super::replay::OwedAnswers,
        #[cfg(wz_place_waits)] leave: Option<&LinkWriter<'_>>,
    ) {
        #[cfg(not(wz_place_waits))]
        let session = LinkWriter::of_session(held);
        #[cfg(not(wz_place_waits))]
        let leave = Some(&session);
        #[cfg(test)]
        if read.is_some() {
            self.takes.record_entries[RecordKind::Interest as usize]
                .fetch_add(1, Ordering::Relaxed);
        }
        let sink = match leave.map(|leave| answer.sink(leave)) {
            // Another send holds the face's place.
            None => None,
            Some(Some(sink)) => Some(sink),
            Some(None) => {
                *owed = super::replay::OwedAnswers::default();
                return;
            }
        };
        let keeps = held.0.engine.asks_faces() && answer.holds_client_south();
        // Put off out of line where the session answers an id once while its answer is owed; one
        // no row could keep owed is answered as it is read, by the step every session makes.
        if let Some(record) = read {
            if super::replay::ANSWER_ONCE_ALLOWED
                && self.answers_current_once()
                && held
                    .0
                    .hand()
                    .owe_link_interest_once(face, record, owed, keeps)
            {
                return;
            }
        }
        held.0
            .hand()
            .step_link_answer(face, read, owed, keeps, sink);
    }

    /// A client's Interest of the face `records` reads, which the session answers none of, kept
    /// under the hold `held` through the face's actions (`Dispatch::keep_client_interest`): its
    /// FUTURE half where the face's peer is a client of a session that may route
    /// (`EngineHalf::keeps_client_interests`), and nothing of any other face's.
    #[cfg(feature = "keeps-client-interests")]
    fn keep_client_interest<X: RecordActions>(
        &self,
        held: &mut LiveCore<'_, L, C, Abi>,
        records: &RecordsLent<'_, X, Abi>,
        record: &InPlaceRecord<'_, '_>,
    ) {
        if held.0.engine.keeps_client_interests() && records.answer.holds_client_south() {
            held.0.hand().keep_client_interest(records.face, record);
        }
    }

    /// A peer's Interest of the face `records` reads, read under the hold `held` into what the
    /// face's link keeps of the key expressions its peer asks for (`Dispatch::note_key_interest`).
    #[cfg(feature = "keyexpr-declare-on-interest")]
    fn note_key_interest<X: RecordActions>(
        &self,
        held: &mut LiveCore<'_, L, C, Abi>,
        records: &RecordsLent<'_, X, Abi>,
        record: &InPlaceRecord<'_, '_>,
    ) {
        held.0
            .hand()
            .note_key_interest(records.face, record, &mut |interest| {
                records.answer.note_peer_key_interest(interest)
            });
    }

    /// What a look at the life of `face` reads at `now_us`: the open, where the life was not
    /// opened yet and is owed it (`UnicastLink::owes_open`), the dial role's while the session's
    /// open is not over, which is over before any look of a session that dials nothing, and that
    /// of a face given to an endpoint beside it (`Self::seat_besides`), a face attached or taken being
    /// opened or taken where it is placed and a group's life reading its own
    /// (`Self::group_input`);
    /// else what the link brings (`DirectFace::next_input`); where the face's record holds a link
    /// taken off a port (`Self::accept_links`), or the last look left the placing of the link its
    /// dial made to the face's place (`Self::leave_placing`), that link's placing through the
    /// face's read slot held as `slot`, under `placing` where its try takes the place, and what it
    /// came to (`Self::begin_handshake`, or nothing while the place is held still). A placing is
    /// left only where a send on another thread may hold the face's place (`threads`), so a build
    /// of one thread hands no `placing`.
    fn look_input<#[cfg(wz_place_waits)] 'p>(
        &self,
        #[cfg(wz_place_waits)] face: &'p DirectFace<L, C, Abi>,
        #[cfg(not(wz_place_waits))] face: &DirectFace<L, C, Abi>,
        core: &mut EngineState<L, C, Abi>,
        #[cfg(any(feature = "listen", feature = "group", wz_place_waits))] slot: &mut RowRead<
            L,
            C,
            Abi,
        >,
        now_us: u64,
        #[cfg(wz_place_waits)] placing: &mut Option<DirectPlacing<'p, L, C, Abi>>,
    ) -> LinkInput {
        #[cfg(feature = "group")]
        if face.words.read.marks.kind() == RowKind::Group {
            return self.group_input(
                face,
                core,
                slot,
                #[cfg(wz_place_waits)]
                placing.as_mut(),
            );
        }
        // First: a link taken off a port, or one whose placing was left to the place. A tell left
        // for a dial instead finds the record holding no link: the dial is made again below. A
        // link its dial made as it began is the dial's answer first (`LinkInput::DialMade`).
        #[cfg(wz_place_waits)]
        let left = face.words.left.take_placing();
        #[cfg(all(feature = "listen", not(wz_place_waits)))]
        let left = false;
        #[cfg(any(feature = "listen", wz_place_waits))]
        if core
            .faces
            .face(face.at())
            .is_some_and(|record| match &record.link {
                #[cfg(feature = "listen")]
                Link::Made((_, MadeLink::Taken(_))) => true,
                Link::Made(_) => left,
                _ => false,
            })
        {
            return self.begin_handshake(
                face,
                core,
                slot,
                #[cfg(wz_place_waits)]
                placing,
            );
        }
        let opens = !self.dial_opened.load(Ordering::Relaxed);
        if core
            .faces
            .get(face.at())
            .is_some_and(|place| place.life.owes_open(opens))
        {
            return LinkInput::Open;
        }
        #[cfg(wz_place_waits)]
        if let Some(input) = self.dial_left(face, core) {
            return input;
        }
        face.next_input(core, now_us)
    }

    /// The dial `face`'s life still owes, whose begin found the row's place for its link not free
    /// (`Self::dial_in_room`), begun again as the life's dial is (`Self::dial_refused`), at the
    /// look the place's tell or the payment of the row's owed parts brings, or any look after: what
    /// it came to. A dial is begun only with the row's place for its link
    /// free, so no dial under way ever answers into a place still held. `None` where the life
    /// owes no dial.
    #[cfg(wz_place_waits)]
    fn dial_left(
        &self,
        face: &DirectFace<L, C, Abi>,
        core: &mut EngineState<L, C, Abi>,
    ) -> Option<LinkInput> {
        let at = face.at();
        let row = core.faces.get(at)?.life.owed_dial()?;
        #[cfg(test)]
        self.takes.dials_left.fetch_add(1, Ordering::Relaxed);
        Some(
            self.dial_refused(core, at, row)
                .unwrap_or_else(|| self.dial_in_room(face, core, row)),
        )
    }

    /// Dial the endpoint at `row` for `face`, as the life asked, where the row's place may take
    /// the link the dial may make at once (`Self::room_takes_link`): what the dial came to. Else
    /// the life stays owed its dial (`Self::dial_left`), the read waiting for no send: where the
    /// last link's parts are held by a send, the place is left a tell whose look begins it; where
    /// the row owes a joined link's parts, the look their payment brings does
    /// (`Self::pay_owed_parts`). Free once, the place stays free until the dial writes it: nothing
    /// else places a link in the row while its life dials.
    #[cfg(wz_place_waits)]
    fn dial_in_room(
        &self,
        face: &DirectFace<L, C, Abi>,
        state: &mut EngineState<L, C, Abi>,
        row: usize,
    ) -> LinkInput {
        if self.room_takes_link(face, state) {
            return face.dial_row(state, row);
        }
        #[cfg(wz_joins_apart)]
        if face.words.left.get() == Left::JoinedOwed {
            return LinkInput::Tick;
        }
        face.leave_to_place();
        LinkInput::Tick
    }

    /// Whether `face`'s row's place may take a link's body now, the one guard every write of a
    /// link in a row passes (a dial's begin, `Self::dial_in_room`; a taken link's row,
    /// `Self::row_for`): the parts of a joined link the row lost, which lie in that place while
    /// the face the link joined may still reach them, paid first (`Self::pay_joined`), and the
    /// parts of its last link gone (`DirectFace::room_free`).
    #[cfg(wz_place_waits)]
    fn room_takes_link(&self, face: &DirectFace<L, C, Abi>, core: &EngineState<L, C, Abi>) -> bool {
        #[cfg(wz_joins_apart)]
        if face.words.left.get() == Left::JoinedOwed && !self.pay_joined(face, core) {
            return false;
        }
        #[cfg(not(wz_joins_apart))]
        let _ = core;
        face.room_free()
    }

    /// Whether the life of the face at `at` is refused its dial of `row` at once, with no why
    /// kept: by a closing session, which dials nothing, as no open of it is left to report one,
    /// and on the dial role's walk at an endpoint that is a face of its own, which had its dial.
    fn dial_refused(
        &self,
        state: &EngineState<L, C, Abi>,
        at: usize,
        row: usize,
    ) -> Option<LinkInput> {
        if !self.begins_dials() {
            return Some(LinkInput::DialRefused);
        }
        #[cfg(feature = "listen")]
        if at == 0 && !state.engine.besides.dial_role_dials(row) {
            return Some(LinkInput::DialRefused);
        }
        #[cfg(not(feature = "listen"))]
        let _ = (state, at, row);
        None
    }

    /// Begin the handshake of the link the face's record holds, made by its last dial or taken off
    /// a port (`MadeLink`): what the life is told of it, `HandshakeBegun`. Where a
    /// send of another thread may hold the face's send place, the link is placed under `placing`,
    /// a hold of that place taken here by a try, since a send that holds the place may wait for
    /// the session's lock: a try that finds the place held leaves the placing to the place
    /// (`Self::leave_placing`), the link kept in the record. On one thread the parts go in at once.
    /// A taken link whose session is not made ended in its handshake, the link closed unread: its
    /// life lets go of the face (`LinkInput::Ended`).
    fn begin_handshake<#[cfg(wz_place_waits)] 'p>(
        &self,
        #[cfg(wz_place_waits)] face: &'p DirectFace<L, C, Abi>,
        #[cfg(not(wz_place_waits))] face: &DirectFace<L, C, Abi>,
        state: &mut EngineState<L, C, Abi>,
        slot: &mut RowRead<L, C, Abi>,
        #[cfg(wz_place_waits)] placing: &mut Option<DirectPlacing<'p, L, C, Abi>>,
    ) -> LinkInput {
        // The link was written in the row's place only once the parts a joined link left there
        // were paid (`Self::room_takes_link`), so the row owes none.
        #[cfg(wz_joins_apart)]
        debug_assert!(
            face.words.left.get() != Left::JoinedOwed,
            "a link is placed in a row that owes a joined link's parts"
        );
        #[cfg(wz_place_waits)]
        let hold = {
            if placing.is_none() {
                *placing = face.site.try_hold_for_placing();
            }
            face.drop_link(slot, PlaceKey::under(state), placing.as_mut());
            match placing.as_mut() {
                Some(hold) => hold,
                None => return self.leave_placing(face),
            }
        };
        // The face's place found once: its link holds the made link, its row names the endpoint
        // the life stands at.
        let place = state
            .engine
            .transport
            .links
            .face_mut(&mut state.faces, face.at());
        let Some(place) = place else {
            return LinkInput::HandshakeRefused(Refused::Endpoint);
        };
        let (opened, made) = match core::mem::replace(&mut place.link, Link::Idle) {
            Link::Made(made) => made,
            held => {
                place.link = held;
                return LinkInput::HandshakeRefused(Refused::Endpoint);
            }
        };
        // The last link goes first, its parts let go of under the hold.
        face.drop_recorded_link(
            state,
            slot,
            #[cfg(wz_place_waits)]
            Some(&mut *hold),
        );
        match self.place_link_session(
            RowPlacing {
                face,
                slot,
                #[cfg(wz_place_waits)]
                placing: hold,
            },
            state,
            opened,
            made,
        ) {
            Ok(()) => {
                #[cfg(all(test, wz_owners, feature = "listen"))]
                if made.role() == SessionRole::Acceptor {
                    self.takes.links_taken.fetch_add(1, Ordering::Relaxed);
                }
                LinkInput::HandshakeBegun
            }
            #[cfg(feature = "listen")]
            Err(_) if made.role() == SessionRole::Acceptor => LinkInput::Ended,
            Err(refused) => {
                let why = match refused {
                    TransportRefusal::EntropyUnavailable => Refused::Fatal,
                    TransportRefusal::NoTask(_) => Refused::Task,
                    _ => Refused::Endpoint,
                };
                if let Some(place) = state.faces.get_mut(face.at()) {
                    place.up.refusal.put(refused);
                }
                LinkInput::HandshakeRefused(why)
            }
        }
    }

    /// Leave the placing of the link the face's record holds (its last dial's or one taken off a
    /// port) to the face's place, whose try found it held by a send, which may wait for the
    /// session's lock: the read waits for no send. The link waits in the face's record, the life
    /// told nothing (its dial made, or the handshake of a taken link running); the row is marked
    /// owed its placing (`DirectFace::left`), and a tell is left to the place, so its holder
    /// wakes the read as it lets go, through the reader the place keeps whether or not it holds
    /// parts (`FaceSite::tell_reader_or_next`). The look that wakening brings tries the place
    /// again (`Self::look_input`). Out of line and cold: a placing finds the place held only where
    /// a send holds it in the instant the read places.
    #[cfg(wz_place_waits)]
    #[cold]
    #[inline(never)]
    fn leave_placing(&self, face: &DirectFace<L, C, Abi>) -> LinkInput {
        face.leave_to_place();
        #[cfg(test)]
        self.takes.placings_left.fetch_add(1, Ordering::Relaxed);
        LinkInput::Tick
    }

    /// `lock`, taken once this thread holds the send place a link of `face`'s row may leave its
    /// face's links under: the place of the face the row's link joined, in `joined_to`, or, where
    /// links of other rows joined the row's own face, that face's, in `placing`. The face's sends
    /// write the batches of its links under that place, and a look that loses or carries over such a
    /// link takes it out of them (`SessionLinkActions::del_link`), so the place is taken first, as a
    /// send takes it, and waited for, since the session's lock is not held yet. The rows' joins are
    /// read again under the lock, as another read's look may have joined a link to the face since:
    /// a reading that asks a place not held lets go of the lock and takes the place first. Where
    /// the faces share the session's send lock it is taken before the place, in `send`
    /// (`Self::hold_parting`). A look of a row with no joined link takes nothing more. Fails as
    /// `lock` does.
    #[cfg(wz_joins_apart)]
    fn lock_parting<'p, H, E>(
        &'p self,
        face: &'p DirectFace<L, C, Abi>,
        placing: &mut Option<DirectPlacing<'p, L, C, Abi>>,
        joined_to: &mut Option<JoinedHold<'p, L, C, Abi>>,
        #[cfg(wz_send_lock)] send: &mut Option<super::SendHeld<'p>>,
        mut lock: impl FnMut() -> Result<H, E>,
    ) -> Result<H, E> {
        loop {
            self.hold_parting(
                face,
                placing,
                joined_to,
                #[cfg(wz_send_lock)]
                send,
            );
            let held = lock()?;
            if Self::parting_held(face, placing.as_ref(), joined_to.as_ref()) {
                return Ok(held);
            }
            drop(held);
            #[cfg(test)]
            self.takes.parting_retakes.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Take, with nothing of the session held, the send place `Self::lock_parting` reads a look of
    /// `face`'s row to ask, where it holds it not yet: the place of a face the row no longer
    /// joined goes before the next is waited for, so no two faces' places are waited for at once.
    #[cfg(wz_joins_apart)]
    fn hold_parting<'p>(
        &'p self,
        face: &'p DirectFace<L, C, Abi>,
        placing: &mut Option<DirectPlacing<'p, L, C, Abi>>,
        joined_to: &mut Option<JoinedHold<'p, L, C, Abi>>,
        #[cfg(wz_send_lock)] send: &mut Option<super::SendHeld<'p>>,
    ) {
        let kernel = face.kernel_row();
        let joins = !core::ptr::eq(kernel, face);
        if !joins && face.words.joined_links.load(Ordering::Acquire) == 0 {
            return;
        }
        #[cfg(test)]
        if self.takes.parting_unread.swap(false, Ordering::AcqRel) {
            return;
        }
        // Where the faces share the session's send lock the place is taken under it, as a send
        // takes them: no send holds the place then, and an operation that holds the lock finds
        // the place free, which a send it tries on the face counts on (`found_held`).
        #[cfg(wz_send_lock)]
        if send.is_none() {
            *send = Some(self.send_held());
            #[cfg(test)]
            self.takes.parting_sends.fetch_add(1, Ordering::Relaxed);
        }
        if !joins {
            if placing.is_none() {
                *placing = Some(face.site.hold_for_placing());
            }
            return;
        }
        if joined_to
            .as_ref()
            .is_some_and(|(row, _)| core::ptr::eq(*row, kernel))
        {
            return;
        }
        drop(joined_to.take());
        *joined_to = Some((kernel, kernel.site.hold_for_placing()));
    }

    /// Whether `placing` and `joined_to` hold the place a look of `face`'s row asks
    /// (`Self::lock_parting`), read under the session's lock, where the rows' joins change.
    #[cfg(wz_joins_apart)]
    fn parting_held(
        face: &DirectFace<L, C, Abi>,
        placing: Option<&DirectPlacing<'_, L, C, Abi>>,
        joined_to: Option<&JoinedHold<'_, L, C, Abi>>,
    ) -> bool {
        let kernel = face.kernel_row();
        if !core::ptr::eq(kernel, face) {
            return joined_to.is_some_and(|(row, _)| core::ptr::eq(*row, kernel));
        }
        placing.is_some() || face.words.joined_links.load(Ordering::Acquire) == 0
    }

    /// Let go of the parts of the joined link `face`'s row lost, its pump gone already, under the
    /// session's lock `core`. The sends of the face the link joined (`DirectFace::kernel_row`)
    /// resolve it under that face's own send place, which a send may hold from before the link
    /// left the face and keep while it waits for the session's lock: the parts go only once that
    /// place was free after the link left. Found free by this try, they go now, through the row's
    /// own place, at once or by its holder (`FaceSite::empty_or_next`). Found held, the row owes
    /// them (`Left::JoinedOwed`), the session is marked (`Session::owes_parts`) and a tell is left
    /// to the held place, whose holder wakes that place's reader as it lets go; the session's own
    /// entry of the pass that wakening brings (`Self::session_came`) tries again
    /// (`Self::pay_owed_parts`). The payment waits for no send: the session's lock is held, which a
    /// send that holds the place may wait for. Whether the parts were paid. Out of
    /// line and cold: a joined link's loss, a row's close and a placing into a row that owes reach
    /// it.
    #[cfg(wz_joins_apart)]
    #[cold]
    #[inline(never)]
    fn pay_joined(&self, face: &DirectFace<L, C, Abi>, core: &EngineState<L, C, Abi>) -> bool {
        let kernel = face.kernel_row();
        if kernel.site.try_hold_for_placing().is_none() {
            // Marked before the tell is left: the tell may be made at once, on this thread, and
            // the pass it brings reads the mark.
            face.words.left.set(Left::JoinedOwed);
            self.owes_parts.store(true, Ordering::Release);
            kernel.site.tell_reader_or_next();
            return false;
        }
        face.words.left.set(Left::None);
        // The row's read forgot the link's facts as it let the link go; this may be another thread.
        face.site.empty_parts_under(PlaceKey::under(core));
        true
    }

    /// Pay the parts each row owes of a joined link it lost (`Self::pay_joined`), under the
    /// session's lock `core` at `now_us`, and let go of the session's mark once none owes any. A row
    /// paid that holds a face is looked at now, and where its life owes a dial whose begin waited
    /// for the parts (`Self::dial_in_room`), that look begins it (`Self::dial_left`): the tell
    /// left to the place the row owed is what woke the read for it, and nothing else does. No
    /// record of such a row holds a made link: none is written in a row that owes parts
    /// (`Self::room_takes_link`). Out of line and cold: the session's own entry runs it only while
    /// the session is marked.
    #[cfg(wz_joins_apart)]
    #[cold]
    #[inline(never)]
    fn pay_owed_parts(&self, core: &mut EngineState<L, C, Abi>, now_us: u64) {
        let mut owed = false;
        for face in self.direct.iter() {
            if face.words.left.get() != Left::JoinedOwed {
                continue;
            }
            if !self.pay_joined(face, core) {
                owed = true;
                continue;
            }
            if face.words.read.marks.walked_to() {
                self.direct.set_rests(face, false);
                self.arm_life(face, now_us);
            }
        }
        if !owed {
            self.owes_parts.store(false, Ordering::Release);
        }
    }

    /// Whether `face`'s row is owed the placing of the link its record holds, left to its place
    /// (`Self::leave_placing`): a look at it is owed, whatever the life's time.
    #[inline(always)]
    fn placing_left(face: &DirectFace<L, C, Abi>) -> bool {
        #[cfg(wz_place_waits)]
        {
            face.words.left.get() == Left::Placing
        }
        #[cfg(not(wz_place_waits))]
        {
            let _ = face;
            false
        }
    }

    /// Whether `face`'s row waits on a place another holds (`Left`): its own, for its placing, or
    /// that of the face its lost joined link joined, for that link's parts. The holder's tell wakes
    /// it, not the life's time, so the row neither rests nor is armed at that time.
    #[cfg(any(feature = "listen", feature = "group", wz_place_waits))]
    #[inline(always)]
    fn waits_on_a_place(face: &DirectFace<L, C, Abi>) -> bool {
        #[cfg(wz_place_waits)]
        {
            face.words.left.get() != Left::None
        }
        #[cfg(not(wz_place_waits))]
        {
            let _ = face;
            false
        }
    }

    /// The text of the endpoint the link `made` for the face at `at` was dialled to or taken on, read
    /// where the session keeps it, and the node it was dialled for, whose zid its InitAck must
    /// carry (`DialNamed::dialled_for`; `found` is the lookup's). The endpoint is the one the
    /// life's row names unless the dial named one apart: the life stands at the dial that made the
    /// link until its handshake is told begun. A taken link's is its port's, and it was dialled for
    /// no node.
    fn made_on<'s>(
        faces: &'s FaceTable<FaceRec<C, L, Abi>>,
        texts: &'s wz_runtime_coop::faces::EndpointTexts<crate::StatePolicy>,
        (at, made): (usize, MadeLink),
        found: Option<wz_runtime_coop::faces::NodeZid>,
    ) -> (Option<&'s str>, Option<wz_runtime_coop::faces::NodeZid>) {
        match made {
            MadeLink::Dialled => match faces.face(at) {
                Some(place) => {
                    let row = place.life.endpoint_row();
                    match place.dial.as_ref() {
                        Some(dial) => (
                            Some(dial.endpoint_text(row, texts)),
                            dial.name().dialled_for(found),
                        ),
                        None => (Some(texts.dial_text(row)), found),
                    }
                }
                None => (None, None),
            },
            #[cfg(feature = "listen")]
            MadeLink::Taken(port) => (port.map(|row| texts.listen_text(row)), None),
        }
    }

    /// The session of the link `opened`, made as `made` says, on the endpoint `Self::made_on` reads,
    /// built in the place of `row`'s face for it, under the caller's hold of that place where a
    /// send of another thread may hold it, and held by the face's link in its handshake, the row's
    /// last link let go of by the caller first (`DirectFace::drop_link`). Never inlined, for the stack: what is built here
    /// lies in this frame alone.
    #[inline(never)]
    fn place_link_session(
        &self,
        row: RowPlacing<'_, '_, L, C, Abi>,
        state: &mut EngineState<L, C, Abi>,
        opened: PlacedOf<FaceRec<C, L, Abi>>,
        made: MadeLink,
    ) -> Result<(), TransportRefusal> {
        let RowPlacing {
            face,
            slot,
            #[cfg(wz_place_waits)]
            placing,
        } = row;
        // The made link's actions are written in the row's room, which the last link's left: the
        // caller let the last link's parts go under its hold of the place, and the actions with
        // them.
        #[cfg(feature = "threads")]
        debug_assert!(
            !face.words.actions_placed.load(Ordering::Acquire),
            "a link is placed only once the last one's actions went"
        );
        // A row whose kernel links of other rows still hold, which joined the face it held and are
        // being closed with it (`DirectIo::end_joined_links`), takes no link until they went: the
        // room its link's kernel is written in is still theirs.
        #[cfg(wz_face_joins)]
        if face.words.kernel_holds.load(Ordering::Acquire) != 0 {
            return Err(TransportRefusal::NoTask(
                wz_runtime_core::error::SpawnRefusal::NoTaskCell,
            ));
        }
        face.words.owes.ready_link();
        // The link's face goes to the tasks of the path its endpoint belongs to, where it asks them.
        #[cfg(feature = "link-tasks")]
        self.paths.place(
            face.at(),
            Self::made_on(
                &state.faces,
                &state.engine.transport.endpoints,
                (face.at(), made),
                None,
            )
            .0,
        );
        // The one value of the link's parameters, written in the kernel's place of the row, which
        // the room's last session left holding nothing, the endpoint's statements written over it
        // there on the way.
        let key = state.engine.link_key()?;
        // SAFETY: the room holds no session (above), and the row's place is this making's alone
        // while the caller holds it.
        let params = state.engine.link_params(key, unsafe {
            kernel_params::<FaceRec<C, L, Abi>>(face.session.place())
        });
        // The face's record at the slot's row names the face its link's session dispatches to.
        let face_id = face.face_id(state).ok_or(TransportRefusal::NoEndpoint)?;
        #[cfg(any(feature = "listen", feature = "group"))]
        let held_face = HeldFace::new(face.at(), face_id);
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let held_face = HeldFace::new(0, face_id);
        // The link's session is made under the session's lock, its pump in the row's receive
        // column, which the read that makes it holds.
        let (rx, beside) = slot.parts_mut();
        let (place, stage) = rx.placing(&state.engine.face_chains);
        // The records each step of the link's session is handed are made where the row keeps
        // them, not as a value of this frame; the row holds them once the link is whole.
        let records = ValuePlace::new(beside.link_place());
        // The link's session is made in the session's namespace and keeps it for its life, as
        // upstream's face takes it from its session's config at open.
        #[cfg(feature = "routing-namespace")]
        let made_in = wz_session_core::session_actions::MadeIn::new(
            state
                .engine
                .config
                .link_namespace(&state.engine.namespace)
                .cloned(),
        );
        #[cfg(not(feature = "routing-namespace"))]
        let made_in = wz_session_core::session_actions::MadeIn::default();
        // The one reader of a link's registry partition is the registry the session keeps
        // (`Session::stats_registry`): a session that keeps none makes none, as for its groups, so
        // a link made after the open takes no memory for counts nothing reads.
        #[cfg(feature = "transport-stats")]
        let made_in = if state.engine.keeps_registry() {
            made_in
        } else {
            made_in.unregistered()
        };
        let mut calls = LinkMaking::<Abi> {
            #[cfg(feature = "queryable")]
            plane: &state.plane,
            #[cfg(feature = "shared-key-ids")]
            key_ids: &state.key_ids,
            #[cfg(not(feature = "queryable"))]
            lent: core::marker::PhantomData,
            face: held_face,
            #[cfg(feature = "shared-key-ids")]
            reads_key_ids: false,
            #[cfg(feature = "shared-key-ids")]
            limits: &state.engine.limits,
            #[cfg(feature = "keyexpr-declare-on-interest")]
            key_interests: key_interests_kept(&state.engine.policy, &state.engine.limits),
            #[cfg(feature = "interceptors")]
            traffic_policy: state.engine.config.link_traffic_policy(),
            #[cfg(feature = "transport-stats")]
            stats_filters: state
                .engine
                .config
                .stats
                .as_ref()
                .map(|stats| &stats.filters)
                .filter(|filters| !filters.is_empty()),
            program_sender: self.program_sender(),
        };
        let (endpoint, node) = Self::made_on(
            &state.faces,
            &state.engine.transport.endpoints,
            (face.at(), made),
            state.engine.found_node(),
        );
        let placed = state.engine.transport.place_wire(
            &mut calls,
            opened,
            OpenedAs {
                face: face_id,
                role: made.role(),
                endpoint,
                node,
                dial_role: face_id == DIAL_FACE,
            },
            params,
            WireMaking {
                made_in,
                local: &state.engine.local,
                entropy: &mut state.engine.entropy,
                clock: &state.engine.session_time,
                timeouts: &state.engine.config.timeouts,
            },
            (
                PumpPlace {
                    place,
                    stage,
                    // SAFETY: the row lies where it was made for the session's life, longer than any
                    // link it holds, and the word is written by the link it is lent to, as its form
                    // allows (`RowWord`); a link let go of may still have it read anew (a close's
                    // re-arm), which costs the next wait a read, and a read reads it only while the
                    // row's link is established (`DirectFace::word_due_us`).
                    #[cfg(any(feature = "listen", feature = "group"))]
                    due: Some(unsafe {
                        wz_session_core::due_word::DueLend::new(NonNull::from(
                            &face.words.due_word.0,
                        ))
                    }),
                    #[cfg(not(any(feature = "listen", feature = "group")))]
                    due: None,
                    // SAFETY: the row lies where it was made for the engine's life
                    // (`DirectFace::init_at`), longer than any link it holds and than any permit of
                    // their promises, each held within a call on the engine; the word is made with the
                    // row and not made again while the row lives.
                    #[cfg(wz_runtime_room_promises)]
                    promises: Some(unsafe {
                        wz_session_core::promise_word::PromiseLend::new(&face.words.promises)
                    }),
                    // Every send of the link's session resolves it through the face's gate, which the
                    // drop of the last link retired.
                    gate: &face.words.gate.0,
                    // The room holds no session: the last link's went with its parts, dropped by the
                    // drop of the link above or, owed, before this placing was made.
                    session: face.session.place(),
                },
                records,
            ),
        )?;
        let PlacedWire {
            session,
            input_wait: input,
            room_wait: room,
            record: _,
            held: link_cell,
        } = placed;
        slot.rx_mut().placed = Some(link_cell.place());
        // The row's gates are the new link's from here: nothing admitted until its Open is.
        // SAFETY: the row's gates are written as the row is (`DirectFace::init_at`).
        session
            .actions
            .reopen_peer(unsafe { face.common.place().as_ref() });
        #[cfg(feature = "shared-key-ids")]
        let reads_key_ids = calls.reads_key_ids;
        #[cfg(not(feature = "shared-key-ids"))]
        let reads_key_ids = false;
        // What the face's set is told of its link, before the link carries anything.
        state.link_tables(held_face, TablesOf::Link { reads_key_ids });
        // SAFETY: the making wrote the records whole at their place (`LinkCalls::wire_parts`), and
        // nothing wrote the row since.
        unsafe { slot.beside_mut().hold_link() };
        #[cfg(any(feature = "listen", feature = "group"))]
        self.direct.set_rests(face, false);
        // No publish whose take came before is sent on the link the place is given now: the
        // number goes ahead of the link, which a publish finds only with the place held.
        #[cfg(any(wz_face_places, wz_send_lock))]
        face.words
            .up_from_take
            .store(self.first_take_after(), Ordering::Relaxed);
        // The face's record holds the link's waits, read once as the link was made, and no handle.
        // A stack whose waits are registrations takes the link's input once, for the link's life
        // (`LinkWaits::attach`): its reads then take what completed rather than gather the link's
        // wait each pass. One that gathers its waits takes nothing here.
        if let Some(on) = input {
            wz_runtime_coop::session_drive::LinkWaits::attach(state.engine.rooms.waits(), on);
        }
        // A session that listens on no port has no socket its links share: the word stays as made.
        #[cfg(all(wz_owners, feature = "listen"))]
        face.words.shares_port.store(
            input.is_some_and(|on| state.engine.transport.links.port_waits_on(on)),
            Ordering::Relaxed,
        );
        #[cfg(any(wz_runtime_resource_snapshot, feature = "link-facts"))]
        let count = KernelCount(session.actions.clone());
        // Input of the link another link's read takes off the socket the two share wakes the row's
        // reader, whichever thread it is by then.
        #[cfg(feature = "udp-listen")]
        link_cell
            .facts()
            .fact_wake_on_input(&face.words.reader.input_waker(self));
        // The place held no parts from the drop of the last link; the link's go in whole, as the
        // parts' making takes it, the parts made where the place keeps them, and what was left to
        // the last link is let go of (`SitePlacing::fill`).
        let placed = PlacedActions::of(
            face,
            link_cell,
            #[cfg(feature = "queryable")]
            state.plane.next_generation(),
        );
        #[cfg(feature = "threads")]
        let reader = self.link_reader(face.at());
        let make = move || DirectParts {
            tx: RowSend::of(RowTx::Link(session)),
            link: Some(LinkCells {
                placed,
                #[cfg(feature = "threads")]
                reader,
            }),
            of: PhantomData,
        };
        #[cfg(wz_place_waits)]
        placing.fill(make);
        #[cfg(not(wz_place_waits))]
        face.site.fill_under(PlaceKey::under(state), make);
        // Heard once the facts were cleared for the link: what was sorted for it before is read by
        // the step due at once below.
        #[cfg(feature = "udp-listen")]
        face.site.facts().hear_sorted();
        // The record keeps a handle on the face's row, which every read of the link goes through
        // (`PlacedLink::wire`). This is the one place the engine places a link, so the one place
        // such a handle is made.
        // SAFETY: the row outlives every read of the handle, by order. (1) The row lies in the
        // engine's table of rows (`FaceSlots`), inline in the engine's fixed place, lent from the
        // session's arena or in an allocation of its own made at its place's first use; each is
        // made once and none moves or is let go of before the table goes, with the engine. (2) The
        // record that keeps the handle is the session's state's, read only under the engine. (3)
        // The handle goes with the record's link: a link let go of or placed over (`put_link`,
        // the link's drop) takes it, and a link placed again is placed from the same row, here.
        // (4) The engine's drop ends the links (`end_links`: each record's link let go of)
        // before its fields go, the table of rows among them; the session's state goes with
        // them, holding no placed link.
        // The handle tells the row's facts the wait on the link's input, before the due below wakes
        // the read that waits on the row (`SiteFacts::tell_wait`).
        let placed = unsafe { DirectPlaced::new(face, input, room) };
        // A pump not stepped yet is due at once: the read that placed it sends its first frame,
        // and the next wait, the open's too, is none.
        self.arm_pump(face, 0);
        #[cfg(any(wz_runtime_resource_snapshot, feature = "link-facts"))]
        let placed = placed.counted_by(count);
        state
            .engine
            .transport
            .links
            .put_link(&mut state.faces, face.at(), Link::Placed(placed));
        Ok(())
    }

    /// The turn of the replay a look at the life owed the link of the face at `at` that is up
    /// (`Session::look`), told through `legs` at `now_us`: the next turn of a paced replay
    /// when one is due, else the whole of it in one lap, which a look owes only the link it brought
    /// up. What the turn left of the link: a turn the replay is given up on ends the link, as a
    /// build whose links are tasks ends it.
    fn turn_replay(
        &self,
        core: &mut EngineState<L, C, Abi>,
        at: usize,
        now_us: u64,
        legs: &mut Legs<'_, C, L, Abi>,
    ) -> TurnEnd {
        if core
            .faces
            .face(at)
            .and_then(|place| FaceRec::up(place))
            .is_none()
        {
            return TurnEnd::Kept;
        }
        let end = core.transfer(at, now_us / 1000, legs);
        // A paced replay's next turn is a look's, which no other event of the face makes: the
        // life's entry is armed at it, under the hold that turned the replay.
        if let (Some(face), Some(next_ms)) = (
            self.direct.get(at),
            core.faces
                .face(at)
                .and_then(|record| record.replay.next_turn_ms()),
        ) {
            self.arm_life(
                face,
                face.words
                    .read
                    .due
                    .life_us()
                    .min(next_ms.saturating_mul(1000)),
            );
        }
        end
    }

    /// Make the read's row of the face table's place `at` before the place takes a face, at the
    /// place's first face or its group's join; a session of its dial role's face alone holds that
    /// row from the open. Whether the row is made.
    // Out of line: the open's ports and groups, an accepted link and a dial beside the first all
    // make a row by this one body.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline(never)]
    pub(super) fn make_row(&self, core: &EngineState<L, C, Abi>, at: usize) -> bool {
        // A row is made once and kept for every face of its place after; only a row made here is
        // one no other thread has reached.
        #[cfg(wz_place_waits)]
        let first = self.direct.get(at).is_none();
        #[cfg(feature = "reassembly-router")]
        let made = make_face_row(&self.direct, at, || core.face_router());
        // A face's fragments rejoin in its link's own buffers: the row holds no Router.
        #[cfg(not(feature = "reassembly-router"))]
        let made = {
            let _ = core;
            make_face_row(&self.direct, at)
        };
        // The place knows its reader before its first parts come, so a placing that finds it
        // held while it holds none is woken all the same (`Self::leave_placing`).
        #[cfg(wz_place_waits)]
        if let Some(face) = made.filter(|_| first) {
            face.site.know_reader(self.link_reader(at));
        }
        made.is_some()
    }

    /// The read's row of the face table's free place `at` as a face that would take the place finds
    /// it (`faces_added::RowFor`): made (`Self::make_row`), with its place for a link free where
    /// the parts of the row's last link went or a try lets them go (`Self::room_takes_link`); else
    /// not a free place yet, a send on another thread holding those parts.
    #[cfg(feature = "listen")]
    pub(super) fn row_for(
        &self,
        core: &EngineState<L, C, Abi>,
        at: usize,
    ) -> faces_added::RowFor<BodyRoom<L>> {
        let Some(face) = self
            .make_row(core, at)
            .then(|| self.direct.get(at))
            .flatten()
        else {
            return faces_added::RowFor::Unmade;
        };
        #[cfg(wz_place_waits)]
        if !self.room_takes_link(face, core) {
            #[cfg(test)]
            self.takes.rows_passed_over.fetch_add(1, Ordering::Relaxed);
            return faces_added::RowFor::Held;
        }
        faces_added::RowFor::Free(face.body.link.room())
    }

    /// Take the connections that wait on the ports the session listens on, the ports `found` marks
    /// first (`PortsFound`), each as a face of its
    /// own: a free row of the face table under the session's lock, chosen before the connection is
    /// taken into the row's place for its link (`Self::free_place`) and given the face
    /// once it is (`AddedFaces::take_face`), its record holding the link and its life told of it.
    /// The link's session is made by the face's first look, armed here, as a dial's made link's is
    /// (`Self::begin_handshake`). Called with no face's slot held. A connection the session has no
    /// room for is closed, told why first under the session's `link-refusal` policy (`refuse_with_reason`); none is taken while the
    /// handshakes under way are as many as the session takes at once, and those wait on their
    /// port (`AddedFaces::hold_ports_while_handshaking`). Under `listen-in-background`, the ports
    /// whose time to be listened on again came are listened on first (`LinkPlan::listen_again`). A
    /// port whose open under way was refused is retried as the session's policy says
    /// (`LinkPlan::after_open`) and judged as the open judges one (`LinkPlan::port_refused`), held
    /// or not: `Err` when that ends the session, which a handle reads closed from then on.
    #[cfg(feature = "listen")]
    fn accept_links(
        &self,
        found: &mut PortsFound,
        #[cfg(feature = "listen-in-background")] now_us: u64,
    ) -> Result<(), SessionClosed> {
        let Some(mut held) = self.live() else {
            return Ok(());
        };
        let core = &mut held.0;
        #[cfg(feature = "listen-in-background")]
        if core.listen_again(now_us).is_err() {
            self.end_with_links();
            return Err(SessionClosed);
        }
        let mut port = 0;
        loop {
            // A hold keeps connections on their port, not the refusal of a port's open from its
            // judgement: a held port answers `Idle` and the walk goes on to the next one.
            core.hold_ports_while_handshaking();
            // The face's row is made at its place's first face, before the place takes it.
            let given = if core.handshakes_full() {
                Err(faces_added::Untaken::Handshaking)
            } else {
                self.free_place(core).ok_or(faces_added::Untaken::Full)
            };
            let refused = match given {
                Ok((place, room)) => {
                    // SAFETY: the row's place for a link is free (`faces_added::RowFor::Free`)
                    // and lies in the row, kept while the session is; the session's lock, held
                    // here, lets nothing else write it.
                    let mut hold = unsafe { InPlace::new(room) };
                    match core
                        .engine
                        .transport
                        .next_accepted(&mut port, found, &mut hold)
                    {
                        None => return Ok(()),
                        Some(Ok((opened, endpoint, row))) => {
                            // The link goes with its owner, unread, out of the row it was written
                            // in where the table gives it no face.
                            if let Ok(at) = core.take_face(place, row) {
                                // Read anew: the turn's callbacks ran since its reading, and the
                                // peer's handshake is timed from here.
                                let now_us = core.now_us();
                                if let Some(place) = core.faces.get_mut(at) {
                                    place.link = Link::Made((opened, MadeLink::Taken(endpoint)));
                                    // Told under this hold, so the next link taken counts its
                                    // handshake. It asks for nothing of the session.
                                    let _ = place.life.input(
                                        LinkInput::Taken,
                                        now_us,
                                        &mut core.engine.lives,
                                    );
                                }
                                self.hold_dialled(at);
                            }
                            continue;
                        }
                        Some(Err(refused)) => refused,
                    }
                }
                Err(untaken) => match self.refuse_unplaced(core, &mut port, found, untaken) {
                    None => return Ok(()),
                    Some(Ok(())) => continue,
                    Some(Err(refused)) => refused,
                },
            };
            let retry = core.after_open();
            if core.port_refused(refused, retry).is_err() {
                self.end_with_links();
                return Err(SessionClosed);
            }
        }
    }

    /// Take the next connection that waits on the ports, as [`Self::accept_links`] does, where the
    /// session gives it no face (`untaken`): taken into a place of this frame and closed there,
    /// told why first where the session holds as many links as it may and its `link-refusal`
    /// policy says so (`refuse_with_reason`), else unread. What the walk of the ports came to:
    /// `None` with no connection left, a port's refusal, or `Ok` with the connection closed. Out
    /// of line and cold: the frame holds a link's place only for a connection past what the session
    /// holds.
    #[cfg(feature = "listen")]
    #[cold]
    #[inline(never)]
    fn refuse_unplaced(
        &self,
        core: &mut EngineState<L, C, Abi>,
        port: &mut usize,
        found: &mut PortsFound,
        untaken: faces_added::Untaken,
    ) -> Option<Result<(), TransportRefusal>> {
        let mut frame = MaybeUninit::<L::Body>::uninit();
        // SAFETY: the place is this frame's, written by nothing else, and the link the accept
        // writes in it goes before the frame does, at the end of this call.
        let mut hold = unsafe { InPlace::new(NonNull::from(&mut frame)) };
        let (opened, _, _) = match core
            .engine
            .transport
            .next_accepted(port, found, &mut hold)?
        {
            Ok(taken) => taken,
            Err(refused) => return Some(Err(refused)),
        };
        if untaken == faces_added::Untaken::Full
            && core.engine.policy.link_refusal()
                == wz_session_core::policy::LinkRefusal::CloseWithReason
        {
            refuse_with_reason(&opened);
        }
        Some(Ok(()))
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
                // SAFETY: `face.site` is the place of the face `face.words.transmit` lies in, which
                // lies in the engine's place until the engine drops; `me` is this thread's word,
                // and the hold reaches nothing of the link.
                match unsafe { face.words.transmit.try_keep(&face.site, me) } {
                    Lend::Lent(()) => {
                        // A publish of another thread finds the place held as by a send.
                        #[cfg(wz_put_marks)]
                        face.words.put_holds.store(true, Ordering::Relaxed);
                        break;
                    }
                    Lend::Empty => break,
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
            // Cleared under the hold, before it is let go of.
            #[cfg(wz_put_marks)]
            if face.words.transmit.kept_by(me) {
                face.words.put_holds.store(false, Ordering::Relaxed);
            }
            face.words.transmit.let_go(me);
        }
        self.transmit_holder.store(0, Ordering::Release);
    }

    /// The turn of the replay the look owed the face at `at` (`Self::turn_replay`), made once the
    /// look let go of the session's lock, through the hold every operation takes. `None` once the
    /// session is closed.
    #[cfg(not(wz_plans))]
    fn replay_face(&self, at: usize, now_us: u64) -> Option<TurnEnd> {
        self.live_on_link(|core, tx| {
            let turn = self.turn_replay(core, at, now_us, &mut Legs::now(tx, None));
            // A turn that ended the replay may leave the face owed what was made meanwhile, which
            // the face's read writes once its link has room.
            #[cfg(not(wz_told_at_once))]
            let _ = self.note_owing(core);
            turn
        })
    }

    /// The turn of the replay the look owed the face at `at` (`Self::turn_replay`), written as
    /// what the face is owed is (`Replays::tell_owed`): under the face's own send place and then
    /// the session's lock, as zenoh-pico's reopen holds its transmit lock across all of it, each
    /// change asked for room once, so the tables note what the link took as it takes it. No other
    /// face's place is held, so no other face waits on this one's link. `None` once the session is
    /// closed.
    #[cfg(wz_plans)]
    #[inline(never)]
    fn replay_face(&self, at: usize, now_us: u64) -> Option<TurnEnd> {
        let face = self.direct.get(at)?;
        let mut send = face.site.hold_send();
        let wire = send
            .as_mut()
            .and_then(|send| send.tx())
            .and_then(|tx| tx.wire());
        let tx = FaceTx {
            #[cfg(wz_face_places)]
            held: Held::Alone {
                #[cfg(feature = "push")]
                at,
                face: &face.words.owes,
                wire,
            },
            #[cfg(not(any(feature = "listen", feature = "group")))]
            wire,
        };
        let mut live = self.live()?;
        let turn = self.turn_replay(&mut live.0, at, now_us, &mut Legs::now(tx, None));
        // What the link had no room for, and what was made meanwhile, the face's read writes once
        // its link has room.
        let _ = self.note_owing(&mut live.0);
        Some(turn)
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
            for at in 0..core.faces.places() {
                let up = core
                    .faces
                    .face(at)
                    .is_some_and(|place| FaceRec::up(place).is_some());
                if up {
                    core.start_replay(at, now_us / 1000);
                    begun = begun.saturating_add(1);
                }
            }
            (now_us, begun)
        };
        let given_up = (0..self.direct.slots().len())
            .filter(|&at| self.replay_face(at, now_us) == Some(TurnEnd::EndsLink))
            .count();
        Some(begun.saturating_sub(given_up))
    }

    /// `decide` on the session's state under its lock, into the plan of a slot of the session's
    /// room taken first (`plan::PlanRoom::take`, which waits for one while every slot is taken),
    /// the plan's legs written to each face once the lock is let go of (`Self::write_plan`): no
    /// face's send place is held across the decision, nor across another face's write, and a
    /// group's row is told by a leg of the plan as a face is. `None` once the session is closed.
    // Inlined whole, around the two bodies every operation shares:
    // the slot and the hold taken before the decision, and the plan written after it.
    #[cfg(wz_plans)]
    #[inline(always)]
    pub(super) fn planned<U>(
        &self,
        decide: impl FnOnce(&mut EngineState<L, C, Abi>, &mut Legs<'_, C, L, Abi>) -> U,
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
        decide: impl FnOnce(&mut EngineState<L, C, Abi>, &mut Legs<'_, C, L, Abi>) -> U,
    ) -> Option<U> {
        let mut planning = self.begin_plan()?;
        let decided = {
            let (core, mut legs) = planning.parts();
            decide(core, &mut legs)
        };
        self.finish_plan(planning, None, own);
        Some(decided)
    }

    /// [`Self::planned`] of an operation whose declaration fails whole where a link refuses it
    /// (`Replays::announce`), and whether a write refused it after the lock: the operation's
    /// to take back, as it does one refused under the lock.
    #[cfg(wz_plans)]
    #[inline(always)]
    pub(super) fn planned_whole<U>(
        &self,
        decide: impl FnOnce(&mut EngineState<L, C, Abi>, &mut Legs<'_, C, L, Abi>) -> U,
    ) -> Option<(U, bool)> {
        let mut planning = self.begin_plan()?;
        let mut made = super::replay::Made::NONE;
        let decided = {
            let (core, mut legs) = planning.parts();
            legs.make_in(&mut made);
            decide(core, &mut legs)
        };
        let refused = self.finish_plan(planning, Some(&mut made), None);
        Some((decided, refused))
    }

    /// A slot of the session's room, taken first (`plan::PlanRoom::take`, which waits for one
    /// while every slot is taken), then the session's lock, and the legs it writes into: what an
    /// operation decides through. No row's send place is held, a group's no more than a face's:
    /// each leg is written once the lock is let go of, under its row's own place
    /// (`Self::write_plan`). `None` once the session is closed.
    #[cfg(wz_plans)]
    #[inline(never)]
    fn begin_plan(&self) -> Option<Planning<'_, L, C, Abi>> {
        #[cfg(test)]
        self.takes.plans_begun.fetch_add(1, Ordering::Relaxed);
        let slot = self.plans.take(OnFull::Block(None), || 0)?;
        let held = PlanHeld(self.live()?);
        Some(Planning {
            engine: self,
            slot,
            held,
        })
    }

    /// The decision `planning` made is done: the rows it declares, `made`, told to the faces, then
    /// the session's lock let go of, then its legs written (`Self::write_plan`), then its slot
    /// given back: whether a write refused the declaration the operation fails whole
    /// (`Made::whole`).
    #[cfg(wz_plans)]
    #[inline(never)]
    fn finish_plan(
        &self,
        planning: Planning<'_, L, C, Abi>,
        made: Option<&mut super::replay::Made>,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
    ) -> bool {
        let Planning { slot, mut held, .. } = planning;
        // What the decision declares and what it left the faces owed is written before its legs,
        // so no message of the plan overtakes a declaration it may name: the free faces first,
        // under the decision's own take, so none waits behind a face whose place another send
        // holds.
        let core = &mut held.0 .0;
        let mut waits = super::ToldFaces::NONE;
        let whole = made.as_ref().and_then(|made| made.whole);
        let mut refused = made.is_some_and(|made| self.write_made(core, made));
        if !self.owes_no_face(core) {
            // The operation takes back what a link refused, so what it left owed is not written.
            if !refused {
                (waits, refused) = self.write_told_decided(core, whole);
            }
            let _ = self.note_owing(core);
        }
        drop(held);
        #[cfg(feature = "gossip")]
        if !waits.is_empty() {
            self.tell_older_lists(None);
        }
        for at in waits.places() {
            refused |= self.write_told_of(at, true, whole);
        }
        // A declaration is told a face by what the tables say it is owed, above, and by no leg.
        if !slot.plan().is_empty() {
            self.write_plan(PlanWrite::Plan(&slot), own);
        }
        refused
    }

    /// Write the legs of the plan in `slot` to each face: each under that face's own send place,
    /// at its ticket's turn. A face whose place another sender holds is passed over and come back
    /// to, and so is one not at its turn; only when every face left is one of those does the writer
    /// wait: for the first held place's sender, or, with none held, on the session's one wait
    /// object until a ticket advances (`plan::PlanRoom::wait_moved`). A face whose link had no
    /// room for the rest of its leg has the leg step aside, its turn passed on
    /// (`plan::FaceLegs::step_aside`), and is waited for with every place let go of, as every
    /// send that may not be dropped waits (`Self::until_room`), and written again. A writer that
    /// waits for no room (`Self::waits_for_no_room`) gives up what its links had none for
    /// (`Self::write_leg_on`), so no leg of it is left. Returns once every leg is written. The one
    /// leg of an answer decided with no plan is written by the same passes
    /// (`Self::answer_after_take`).
    #[cfg(wz_plans)]
    #[inline(never)]
    fn write_plan(&self, legs: PlanWrite<'_, '_>, own: Option<&dyn SendTo<C, SinkOf<L>>>) {
        #[cfg(test)]
        if legs.slot().is_some() {
            self.takes.plans_written.fetch_add(1, Ordering::Relaxed);
        }
        let mut pass = |spent: bool, again: Option<&Again>, no_room: &mut DroppedOn| {
            let pass = PlanPass { spent, again };
            match legs {
                PlanWrite::Plan(slot) => self.write_legs(slot, own, pass, no_room),
                #[cfg(feature = "queryable")]
                PlanWrite::Answer { leg, .. } => {
                    self.write_answer_leg(legs, leg.at, own, pass, no_room)
                }
            }
        };
        let mut no_room = DroppedOn::none(0);
        pass(false, None, &mut no_room);
        self.until_room(
            0,
            &SendWait::of(false),
            ((), no_room),
            super::room_wait::EachPass::new(&mut pass),
            |()| (),
        );
    }

    /// One pass of `Self::write_plan`, `pass`: write the plan's legs until each is written or
    /// every leg left stepped aside for want of room, their faces put in `no_room`
    /// (`Self::write_leg_on`).
    #[cfg(wz_plans)]
    fn write_legs(
        &self,
        slot: &PlanSlot<'_>,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
        pass: PlanPass<'_>,
        no_room: &mut DroppedOn,
    ) {
        loop {
            // The faces of this pass alone: a leg that had no room in a pass before may have been
            // written since.
            let mut aside = DroppedOn::none(0);
            match self.write_pass(slot, own, pass, &mut aside) {
                LegsLeft::None => return,
                LegsLeft::NoRoom => {
                    *no_room = aside;
                    return;
                }
                LegsLeft::Held(at) => {
                    if let Some(face) = self.direct.get(at) {
                        let _ = self.write_leg(face, at, PlanWrite::Plan(slot), own, pass, true);
                    }
                }
                LegsLeft::NotAtTurn => {
                    let _ = self
                        .plans
                        .wait_moved(|| self.any_at_turn(slot).then_some(()), || None);
                }
            }
        }
    }

    /// Write each leg of the plan in `slot` whose face is at its turn and whose send place is free
    /// now, by the pass `pass` (`Self::write_leg_on`): what is left, the place of each face whose
    /// link had no room put in `no_room`. A face whose place another sender holds is waited for
    /// before one whose link had no room, which is waited for before a turn.
    #[cfg(wz_plans)]
    fn write_pass(
        &self,
        slot: &PlanSlot<'_>,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
        pass: PlanPass<'_>,
        no_room: &mut DroppedOn,
    ) -> LegsLeft {
        let mut left = LegsLeft::None;
        for (at, face) in self.direct.slots().enumerate() {
            let Some(face) = face else {
                continue;
            };
            let Some(leg) = face.words.legs.leg(slot.at()) else {
                continue;
            };
            #[cfg(feature = "link-times")]
            if pass.again.is_some_and(|again| again.leaves(at)) {
                continue;
            }
            // A leg that stepped aside for want of room is written at no turn.
            if !face.words.legs.at_turn(leg) && !face.words.legs.is_aside(slot.at()) {
                if left == LegsLeft::None {
                    left = LegsLeft::NotAtTurn;
                }
                continue;
            }
            match self.write_leg(face, at, PlanWrite::Plan(slot), own, pass, false) {
                LegWrite::Written => {}
                LegWrite::Held => {
                    if !matches!(left, LegsLeft::Held(_)) {
                        left = LegsLeft::Held(at);
                    }
                }
                LegWrite::NoRoom => {
                    no_room.insert(at);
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
            face.words.legs.leg(slot.at()).is_some_and(|leg| {
                face.words.legs.at_turn(leg) || face.words.legs.is_aside(slot.at())
            })
        })
    }

    /// Write the leg `legs` hold for `face`, the face at place `at`, under its send place, by the
    /// pass `pass` (`Self::write_leg_on`): the place tried, or waited for only that face's sender
    /// where `wait`. A row whose link joined another row's face is written with that face's place
    /// held as well (`DirectFace::hold_face`). What it came to: a leg its link had no room for steps
    /// aside and is written by the next pass.
    #[cfg(wz_plans)]
    #[inline(never)]
    fn write_leg(
        &self,
        face: &DirectFace<L, C, Abi>,
        at: usize,
        legs: PlanWrite<'_, '_>,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
        pass: PlanPass<'_>,
        wait: bool,
    ) -> LegWrite {
        #[cfg(wz_joins_apart)]
        let joined_to = face.hold_face(wait);
        #[cfg(wz_joins_apart)]
        if matches!(joined_to, Lend::Held) {
            return LegWrite::Held;
        }
        let held = if wait {
            #[cfg(test)]
            self.takes.plan_place_waits.fetch_add(1, Ordering::Relaxed);
            face.site.hold_send().map_or(Lend::Empty, Lend::Lent)
        } else {
            face.site.try_hold_send()
        };
        let mut send = match held {
            Lend::Held => return LegWrite::Held,
            Lend::Empty => None,
            Lend::Lent(send) => Some(send),
        };
        let tx = send.as_mut().and_then(|send| send.tx());
        let stopped = self.write_leg_on(face, at, legs, tx.as_deref(), own, pass);
        drop(send);
        #[cfg(wz_joins_apart)]
        drop(joined_to);
        // A plan's leg written, or one that stepped aside for want of room, passed the face's turn
        // on; an answer's holds no turn.
        if legs.slot().is_some() {
            self.plans.ring();
        }
        LegWrite::of(stopped)
    }

    /// Write the leg `legs` hold for `face`, the face at place `at`, through `tx`, what its send
    /// place holds, which the caller holds, then pass the face's turn on: a group's row's leg
    /// through the group's send part (`Self::write_group_leg`), any other through the wire. A leg
    /// decided on a link the face holds no more writes nothing, nor does a face whose place holds
    /// no wire now: the face's next link is told everything by its replay. A leg to a face tells it
    /// the operation's own message alone, as a declaration is told by the one writer of what a
    /// face is owed (`Replays::tell_owed`); one the link refuses is answered by
    /// `Self::leg_refused`.
    ///
    /// The link is asked for room once and waited for by no send (`RoomAsk::Tries`), the place
    /// being held: a wait under it would hold up the read of the face, which takes the place to
    /// answer its peer. An entry the link has no room for is left in the leg with every later one,
    /// the leg stepping aside (`FaceLegs::step_aside`), and the write answers `true`: the writer
    /// waits for room with the place let go of and writes the rest (`Self::write_plan`). Once
    /// that wait is spent (`PlanPass::spent`), the link is asked once more (`RoomAsk::Spent`)
    /// and an entry with no room is its message's congestion past its wait, which the session's
    /// `tx-expiry-keeps-session` policy settles. A face another send's wait for its room stands
    /// ahead of the plan's on (`Self::passes_over`, as `PlanPass::again` says) is a face with no
    /// room for the whole leg, which steps aside and passes the face's turn on, so no plan behind
    /// it in the face's turns waits on the line too.
    #[cfg(wz_plans)]
    fn write_leg_on(
        &self,
        face: &DirectFace<L, C, Abi>,
        at: usize,
        legs: PlanWrite<'_, '_>,
        tx: Option<&RowSend<L, C>>,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
        pass: PlanPass<'_>,
    ) -> bool {
        #[cfg(feature = "group")]
        if let Some(group) = tx.and_then(RowSend::group) {
            self.write_group_leg(face, legs, group, own);
            return false;
        }
        let wire = tx.and_then(RowSend::wire);
        let slot = legs.slot();
        let planned = match legs {
            PlanWrite::Plan(slot) => face.words.legs.leg(slot.at()),
            #[cfg(feature = "queryable")]
            PlanWrite::Answer { leg, .. } => Some(plan::Leg::own_on(leg.link)),
        };
        // A leg decided on a link the gate has since retired is not written on the next: that
        // link's replay tells its peer everything the session holds.
        let leg = planned.filter(|leg| leg.is_on(face.words.gate.link()));
        // The operation's own message is told its outcome on the face whatever it is, so an
        // operation that asked the face takes it back; a leg written on no link is told as one
        // whose link ended before the write, which it is.
        let own = own.map(|own| Noted {
            own,
            took: core::cell::Cell::new(false),
        });
        let noted = own.as_ref().map(|own| own as &dyn SendTo<C, SinkOf<L>>);
        // A message that names its key by what each face's link was told waits for nothing the
        // face is owed (`SendTo::to_face`).
        let ahead = own.as_ref().is_some_and(|own| own.own.to_face(at));
        // The entries of the leg this write leaves for want of room, and those the session's reader
        // gave up for it.
        let mut left = 0u16;
        let mut given_up = 0u16;
        let on_link = leg.is_some() && wire.is_some();
        if let (Some(leg), Some(wire)) = (leg, wire) {
            // A test may have the face's link refuse what the leg tells it, the link kept.
            #[cfg(test)]
            let refused_by_test =
                self.takes.refuse_own_at.load(Ordering::Relaxed) == at.wrapping_add(1);
            #[cfg(not(test))]
            let refused_by_test = false;
            let before = wire.actions.set_room_ask(pass.room_ask());
            // The leg's sends are named by its plan's slot and its ticket, which no other writer
            // holds while this one writes the plan, and which this writer comes back with once
            // it waited for room (`SessionLinkActions::set_chain_sender`). A writer that waits for
            // no room (`Self::waits_for_no_room`) does not come back, and names none, but for the
            // program of a session it drives, which comes back with what it was refused after a
            // step (`Self::program_sender`).
            let reader = self.waits_for_no_room();
            // An answer's are named as the write that decided it named them.
            let sender = match (legs, self.program_sender()) {
                #[cfg(feature = "queryable")]
                (PlanWrite::Answer { sender, .. }, _) => sender,
                (_, Some(program)) => program,
                (_, None) if reader => 0,
                (PlanWrite::Plan(slot), None) => {
                    ((slot.at() as u64).saturating_add(1) << 32) | u64::from(leg.ticket)
                }
            };
            let named = wire.actions.set_chain_sender(sender);
            let (refused, stopped) = if refused_by_test {
                (false, 0)
            } else if self.passes_over(at, pass.again, || wire.actions.keeps_chain_for(sender))
                // A face still owed changes of the declarations is written them first, as one with
                // no room while it owes any: the leg may name what they declare.
                || (self.told_owes(at)
                    && self.tell_owed_on(at, &wire.actions, None).owes
                    && !ahead)
            {
                (false, leg.entries)
            } else {
                write_entries(leg.entries, &wire.actions, noted)
            };
            wire.actions.set_chain_sender(named);
            wire.actions.set_room_ask(before);
            left = stopped;
            // A writer that waits for no room (`Self::waits_for_no_room`) gives up what the link
            // had no room for, so no leg is left to wait for. The session is kept.
            if reader {
                given_up = core::mem::take(&mut left);
            }
            // A stream whose sends ended under the write is not ended here: its receive ends it
            // once it has read what its peer sent before its end, which an end asked of it now
            // would lose.
            if refused && !super::replay::ended_stream(&wire.actions) {
                self.leg_refused(face, at);
            }
        } else {
            self.wrote_off_link();
        }
        // Told once its entry is written: an entry left for room is told by the write that sends
        // it, and the entries a write of part of the leg sent are no more the leg's. An entry the
        // reader's write gave up for room was not taken, whatever its send answered. A leg that met
        // no link of its face is told as such, so a peer's get passes over the face.
        let own_told = own.is_some() && planned.is_some_and(|leg| leg.entries & !left != 0);
        if let Some(own) = own.filter(|_| own_told) {
            if on_link {
                let took = own.took.get() && given_up == 0;
                own.own.told(at, took);
            } else {
                own.own.told_no_link(at);
            }
        }
        // An answer's leg is the write's own, kept in no face's legs.
        if left != 0 {
            if let Some(slot) = slot {
                face.words.legs.step_aside(slot.at(), left);
            }
            return true;
        }
        if let Some(slot) = slot {
            face.words.legs.written(slot.at());
        }
        false
    }

    /// Write the leg `legs` hold for the group's row `face`, whose send place the caller holds,
    /// through `group`, the group's send part it holds: each change in the group's own words
    /// (`group::GroupTx::tell`), the operation's own message through that same part
    /// (`SendTo::answer_group`). A group takes each message or counts it a congestion drop, as a put on
    /// the group is, so its leg never steps aside, and it keeps no list of what it was told, so no
    /// replay owes it what its leg could not tell.
    #[cfg(all(wz_plans, feature = "group"))]
    fn write_group_leg(
        &self,
        face: &DirectFace<L, C, Abi>,
        legs: PlanWrite<'_, '_>,
        group: &GroupTxOf<L, C>,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
    ) {
        // An answer's leg is the operation's own message alone.
        #[cfg(feature = "queryable")]
        let Some(slot) = legs.slot() else {
            #[cfg(all(test, feature = "app-transport", feature = "threads"))]
            group.count_told();
            if let Some(own) = own {
                own.answer_group(group);
            }
            return;
        };
        #[cfg(not(feature = "queryable"))]
        let PlanWrite::Plan(slot) = legs;
        if let Some(leg) = face.words.legs.leg(slot.at()) {
            #[cfg(all(test, feature = "app-transport", feature = "threads"))]
            group.count_told();
            let plan = slot.plan();
            let entries = (0..plan::PLAN_ENTRIES).filter(|index| leg.entries & (1 << index) != 0);
            for index in entries {
                if let Some(change) = plan.entry(index) {
                    group.tell(&super::replay::told_back(change, plan));
                }
                #[cfg(feature = "queryable")]
                if let Some(own) = own.filter(|_| plan.is_own(index)) {
                    own.answer_group(group);
                }
            }
        }
        #[cfg(not(feature = "queryable"))]
        let _ = own;
        face.words.legs.written(slot.at());
    }

    /// The leg of an answer to the row at place `at`, read under the take that decides it, as a
    /// plan's decision reads a face's (`plan::LegsOf`): `None` where the place holds no row,
    /// which is written nothing.
    #[cfg(all(wz_plans, feature = "queryable"))]
    pub(super) fn answer_leg(&self, at: usize) -> Option<AnswerLeg> {
        self.direct.get(at).map(|face| AnswerLeg {
            at,
            link: face.words.gate.link(),
        })
    }

    /// Write `own`, the answer `leg` was decided for, once the take that decided it is let go of,
    /// by the write of a plan's legs (`Self::write_plan`) with no plan: under its row's send
    /// place, tried, and waited for only while another send holds it, by passes within a blocking
    /// message's wait. A pass whose link had no room lets the place go and waits with nothing
    /// held, and the next pass writes the answer again; a writer that waits for no room
    /// (`Self::waits_for_no_room`) gives it up there instead, as it gives up a plan's leg
    /// (`Self::write_leg_on`).
    #[cfg(all(wz_plans, feature = "queryable"))]
    pub(super) fn answer_after_take(&self, leg: AnswerLeg, own: &dyn SendTo<C, SinkOf<L>>) {
        let sender = self.chain_sender();
        self.write_plan(PlanWrite::Answer { leg, sender }, Some(own));
    }

    /// One pass of the write of an answer's leg `legs` to the row at place `at`
    /// (`Self::answer_after_take`), `pass`: the row's place tried, then waited for while another
    /// send holds it, as a plan's write comes back to a held place (`Self::write_legs`); the row
    /// put in `no_room` where its link had none.
    #[cfg(all(wz_plans, feature = "queryable"))]
    fn write_answer_leg(
        &self,
        legs: PlanWrite<'_, '_>,
        at: usize,
        own: Option<&dyn SendTo<C, SinkOf<L>>>,
        pass: PlanPass<'_>,
        no_room: &mut DroppedOn,
    ) {
        #[cfg(feature = "link-times")]
        if pass.again.is_some_and(|again| again.leaves(at)) {
            return;
        }
        let Some(face) = self.direct.get(at) else {
            return;
        };
        let mut wrote = self.write_leg(face, at, legs, own, pass, false);
        if wrote == LegWrite::Held {
            wrote = self.write_leg(face, at, legs, own, pass, true);
        }
        if wrote == LegWrite::NoRoom {
            no_room.insert(at);
        }
    }

    /// The link of `face`, the face at place `at`, refused the operation's own message at its leg,
    /// under the face's send place, which the caller holds. Where a refusal excludes
    /// (`declaration-refusal-excludes`) the face leaves the view and its link ends, as one that
    /// refused under the lock does (`Replays::exclude_refused_now`), under the session's lock, taken
    /// after the place as the locks' order has it; the face is then marked due and the reader
    /// woken. Without the feature a refusal is the refusing face's miss alone.
    #[cfg(any(wz_plans, wz_request_places))]
    #[cold]
    #[inline(never)]
    pub(super) fn leg_refused(&self, face: &DirectFace<L, C, Abi>, at: usize) {
        if !cfg!(feature = "declaration-refusal-excludes") {
            return;
        }
        let Some(mut live) = self.live() else {
            return;
        };
        let core = &mut live.0;
        core.exclude_refused_now(at);
        core.engine.ledger.owe();
        drop(live);
        self.wake_face(face);
    }

    /// What wakes the reader that waits on the link of the face of row `at`, which a send that
    /// leaves the link owing a write wakes (`WireParts::reader`): the session's, or, while a thread
    /// of the read team owns the face, that one. None where the session's stack gives no wake, whose
    /// reader finds the write at its wait's bound, and, where the team's threads own faces, for a
    /// row the table has not made. There the waker is the row's own record (`LinkReader`), so a
    /// link placed after the open takes no memory for it.
    #[cfg(feature = "threads")]
    fn link_reader(&self, at: usize) -> Option<core::task::Waker> {
        #[cfg(wz_owners)]
        {
            self.direct
                .get(at)
                .map(|face| face.words.reader.waker(self))
        }
        #[cfg(not(wz_owners))]
        {
            let _ = at;
            self.reader_wake.clone()
        }
    }

    /// Mark `face` due and wake the reader, so the face's turn is made.
    #[cfg(any(wz_plans, wz_request_places))]
    fn wake_face(&self, face: &DirectFace<L, C, Abi>) {
        self.arm_pump_earlier(face, 0);
        // On one thread no reader waits beside this call.
        #[cfg(feature = "threads")]
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
        // The face may be owned by a thread of the team, which waits on its own set.
        #[cfg(wz_owners)]
        self.wake_owner(face.at());
    }

    /// Number the take of a publish that holds `core`, and read the places of the faces whose
    /// link is up and that `reach` takes the publish to: the faces the publish's legs go to, read
    /// once under the take that decides it (`Self::put_on_faces`), a set the publish keeps on its
    /// own stack and its number the set's mark, so no take reads another's. The faces up are the
    /// set the last take kept (`handed::FacesUp`) until a change of a link moves the generation it
    /// is kept at. A reach that takes every face up (`Reach::takes_every_face`) is that set and
    /// reads no face; one that states a set, a filter, a node or a gate judges the faces the set
    /// names alone. The one walk below does both: over the kept set's places, or over every place
    /// of the table where the set is to be read again.
    #[cfg(wz_reached_faces)]
    pub(super) fn faces_reached(
        &self,
        core: &EngineState<L, C, Abi>,
        reach: Reach<'_>,
    ) -> DroppedOn {
        let take = self.next_put();
        let every = reach.takes_every_face();
        let generation = core.engine.transport.links.generation();
        let kept = core.engine.faces_up.kept(generation);
        #[cfg(test)]
        if kept.is_none() {
            self.takes.faces_up_reads.fetch_add(1, Ordering::Relaxed);
        }
        // Every change of a face's link moves the generation: a test build reads the faces anew
        // at every take, and finds them as the kept set holds them.
        #[cfg(all(test, feature = "std"))]
        if let Some(up) = &kept {
            let mut fresh = DroppedOn::none(generation);
            for (at, _) in core.up_wires_on(Reach::every()) {
                fresh.insert(at);
            }
            assert!(
                *up == fresh,
                "the faces up moved under a generation that stands"
            );
        }
        if let (true, Some(up)) = (every, kept) {
            return up.stamped(take);
        }
        let mut up = DroppedOn::none(generation);
        let mut reached = DroppedOn::none(take);
        let places = core.faces.places();
        let mut from = 0;
        while let Some(at) = match &kept {
            Some(kept) => kept.next_from(from),
            None => (from < places).then_some(from),
        } {
            from = at.saturating_add(1);
            let Some(face) = core.faces.face(at) else {
                continue;
            };
            if kept.is_none() {
                if FaceRec::up(face).is_none() {
                    continue;
                }
                up.insert(at);
            }
            if every || core.reaches_face(&reach, face) {
                reached.insert(at);
            }
        }
        if kept.is_none() {
            core.engine.faces_up.keep(up);
        }
        reached
    }

    /// Narrow `reached`, the faces a take kept a put for, to those the nodes `asked` names are at,
    /// and note each face left in its report, as the take that decides a put notes the faces it
    /// reached (`FaceWires::note_leg`), read off the words each face tells with nothing of the
    /// session held. Whether the put goes to those faces: not where none is left, where a face tells
    /// no node, nor where the set stands for faces it names by no place, which the take answers, and
    /// then nothing is noted.
    ///
    /// A link the place was given after the set was read is told apart by the send, with the
    /// place held (`Self::up_when_read`), whichever node was read here.
    // Out of line: a write that asks nothing of its faces never enters it.
    #[cfg(wz_kept_asks)]
    #[inline(never)]
    pub(super) fn narrow_kept(&self, asked: &KeptAsks<'_>, reached: &mut DroppedOn) -> bool {
        if reached.is_every() {
            return false;
        }
        let mut from = 0;
        while let Some(at) = reached.next_from(from) {
            from = at.saturating_add(1);
            // A face that tells no node lost its link: its place is free by now, or it goes on over
            // the links that joined it, whose node the session's own record of the face says.
            let Some(facts) = (self.direct.get(at).map(|face| face.site.facts()))
                .filter(|facts| facts.has_node())
            else {
                return false;
            };
            #[cfg(wz_kept_lists)]
            if let Some(nodes) = asked.nodes {
                if !nodes.nodes().iter().any(|node| facts.reaches(node)) {
                    reached.set(at, false);
                }
            }
            #[cfg(not(wz_kept_lists))]
            let _ = facts;
        }
        if reached.is_empty() {
            return false;
        }
        #[cfg(wz_kept_reports)]
        if let Some(report) = asked.report() {
            let mut from = 0;
            while let Some(at) = reached.next_from(from) {
                from = at.saturating_add(1);
                let Some(face) = self.direct.get(at) else {
                    continue;
                };
                let node = face.site.facts().node();
                let link = face.words.link_slot.link();
                // Read after the node: a link the place was given since is told with its node, and
                // the number was written before the link was placed.
                let since = face.words.up_from_take.load(Ordering::Relaxed);
                let outcome = if node.is_some() && since <= reached.as_of() {
                    super::link_report::LinkOutcome::Dropped
                } else {
                    super::link_report::LinkOutcome::NoRoute
                };
                report.note_face(at, link, node.as_ref(), outcome);
            }
        }
        true
    }

    /// Step the batch window of each face's link (`batch_link`) under a hold of that face's send
    /// place alone, with nothing of the session's lock taken, as zenoh-pico's batch steps each
    /// peer's transport under its transmit lock alone: the rows a read walks
    /// (`PumpRows::walked_at`), each face's link whose session is established now, a link that joined
    /// another row's face with that face's place held as well (`DirectFace::hold_face`). A group's row
    /// is the groups' step's (`Self::on_group_rows`). Where `owes` is asked, the same hold has
    /// the link write what it owes its stack (`LentLink::write_owed_now`), and `owes` keeps
    /// whether a stack failed that write and which link, the first, still owes once its hold told it.
    /// With no step no window is touched, and the holds write the links' debts alone.
    #[cfg(any(wz_face_places, wz_send_lock))]
    pub(super) fn step_face_windows(
        &self,
        step: Option<BatchStep>,
        steps: &BatchSteps,
        #[cfg(wz_window_waits)] mut owes: Option<&mut WindowOwes>,
    ) {
        for (_, face) in self.direct.walked_at() {
            #[cfg(any(feature = "listen", feature = "group"))]
            if face.words.read.marks.kind() != RowKind::Face {
                continue;
            }
            #[cfg(all(test, any(feature = "push", all(feature = "listen", wz_face_places))))]
            self.takes.place_tries.fetch_add(1, Ordering::Relaxed);
            #[cfg(wz_joins_apart)]
            let _joined_to = face.hold_face(true);
            let site = &face.site;
            let stepped = site.lend(|parts| {
                #[cfg(wz_runtime_link_owes)]
                let mark = site.facts().write_mark();
                let stepped = parts
                    .tx
                    .wire()
                    .filter(|wire| wire.actions.is_established())
                    .map(|wire| {
                        if let Some(step) = step {
                            batch_link(&wire.actions, step, steps);
                        }
                    });
                #[cfg(wz_window_waits)]
                if let (Some(()), Some(owes)) = (stepped, owes.as_deref_mut()) {
                    if parts
                        .link()
                        .is_some_and(|link| link.write_owed_now().is_err())
                    {
                        owes.failed = true;
                    }
                }
                #[cfg(wz_runtime_link_owes)]
                site.tell_written(mark, parts);
                stepped
            });
            #[cfg(wz_window_waits)]
            if let (Some(Some(())), Some(owes)) = (stepped, owes.as_deref_mut()) {
                let facts = site.facts();
                if !owes.owing && facts.owes_write() {
                    owes.owing = true;
                    owes.on = facts.wait();
                }
            }
            #[cfg(not(wz_window_waits))]
            let _ = stepped;
        }
    }

    /// The faces' legs of a publish whose take read `reached` (`Self::put_on_faces`): `leg`
    /// on each face that take found up (`Self::faces_reached`), in the order of the face table,
    /// under a hold of the face's send place taken as [`Self::live_on_link`] takes each and let go
    /// of before the next face's is taken, so no thread holds two faces' places and a face that
    /// waits holds up no other. A droppable publish's place is tried (`Self::face_leg`). `leg`
    /// reaches the held face alone, with nothing of the session held. A face the take did not find
    /// up, one at rest among them, is passed over and its place not tried; a face whose place holds
    /// no parts, or a link it was given after the take, is not handed to `leg`. A pass made again
    /// for the faces `again` names passes over every other. What the last leg that failed came
    /// to, if one did. What a test counts the legs of a publish by.
    #[cfg(all(wz_face_writes, test, feature = "std"))]
    #[inline(always)]
    pub(super) fn on_face_legs<P: ?Sized>(
        &self,
        droppable: bool,
        reached: &DroppedOn,
        again: Option<&DroppedOn>,
        leg: &mut (impl FaceLeg<C, SinkOf<L>, P> + ?Sized),
        pass: &mut P,
    ) -> Option<FanoutError> {
        self.walk_face_legs(droppable, false, reached, again, leg, pass)
    }

    /// [`Self::on_face_legs`], a droppable publish judged on all of its faces together where
    /// `whole` (`held-publish-drop = every-face`): its first face is judged by the try its own leg
    /// is sent under, the publish sent to none where that drops it, and the place of each face
    /// after it is waited for, as it was judged before (`Self::held_past_first`).
    #[cfg(wz_face_writes)]
    #[inline(always)]
    pub(super) fn walk_face_legs<P: ?Sized>(
        &self,
        droppable: bool,
        whole: bool,
        reached: &DroppedOn,
        again: Option<&DroppedOn>,
        leg: &mut (impl FaceLeg<C, SinkOf<L>, P> + ?Sized),
        pass: &mut P,
    ) -> Option<FanoutError> {
        let mut walk = self.place_walk(droppable, whole);
        // The faces are walked by the bits of the set the pass is for, those a pass after the first
        // offers the leg again to or else those the take found up (`Self::set_places`), and no
        // other row is read, as zenoh-pico's put reads its one transport and walks no table: a set
        // of one face is one turn of the walk.
        for at in self.set_places(again.unwrap_or(reached)) {
            if let Some(ended) = self.send_on_place(&mut walk, at, reached, again, leg, pass) {
                return ended;
            }
        }
        self.walk_ends(&walk)
    }

    /// The places `walked` names, lowest first: a word of its bits copied once and its bits taken
    /// lowest first, its end the end of the walk. A set that stands for every face names no place
    /// by its bits: it has no words to walk, and its places are the masks past them, every row the
    /// walk reaches up to the last made. The one walk of a set of faces, a pass's
    /// (`Self::walk_face_legs`) and its judgement's on every face (`Self::held_past_first`).
    #[cfg(wz_face_writes)]
    #[inline(always)]
    fn set_places<'s>(&self, walked: &'s DroppedOn) -> SetPlaces<'s> {
        if walked.is_every() {
            let to = self
                .direct
                .walked_at()
                .last()
                .map_or(0, |(at, _)| at.wrapping_add(1));
            SetPlaces::over(&[], to)
        } else {
            SetPlaces::over(walked.held(), 0)
        }
    }

    /// What a walk of a publish's faces' legs keeps from one face to the next
    /// ([`Self::walk_face_legs`]), a `droppable` one judged on all of its faces where `whole`.
    #[cfg(wz_face_writes)]
    #[inline(always)]
    fn place_walk(&self, droppable: bool, whole: bool) -> PlaceWalk {
        PlaceWalk {
            droppable,
            whole,
            tries: droppable,
            failed: None,
            // A face a blocking send waits on for its room is passed over by a droppable leg
            // before its place is taken (`BehindWaiters`): the room the wait is for is not given
            // to the droppable send that happens to look first.
            #[cfg(wz_behind_waiters)]
            behind: BehindWaiters::new(droppable && !whole, self.wait_before_drop_us),
        }
    }

    /// The leg of a walk on the face at place `at`, one of the set the walk is for
    /// ([`Self::walk_face_legs`]): the one body every face of a publish's pass is sent its leg by,
    /// under its own place (`Self::face_leg`). A face whose row is gone, whose link is not the one
    /// the take that read `reached` found, which a pass before this one did not choose (`again`),
    /// or behind whose waiter a droppable leg is passed over, is not sent it. `Some` of what the
    /// walk answers where the leg's drop ends it, a publish judged whole dropped on this face.
    #[cfg(wz_face_writes)]
    #[inline(always)]
    fn send_on_place<P: ?Sized>(
        &self,
        walk: &mut PlaceWalk,
        at: usize,
        reached: &DroppedOn,
        again: Option<&DroppedOn>,
        leg: &mut (impl FaceLeg<C, SinkOf<L>, P> + ?Sized),
        pass: &mut P,
    ) -> Option<Option<FanoutError>> {
        // Read in the walk, not through the store's one out-of-line read of a row: the walk reads
        // one row a face it sends to.
        #[cfg(test)]
        self.takes.rows_walked.fetch_add(1, Ordering::Relaxed);
        let face = self.direct.store().get(at)?;
        // The place is one of the set walked, so the take's set names it unless a pass before
        // chose it: what is left to ask of the face is when it took its link.
        if !face.up_when_read(reached) || again.is_some_and(|_| !reached.contains(at)) {
            return None;
        }
        #[cfg(wz_behind_waiters)]
        if walk.behind.drops(&self.rooms, self.held_drop, at) {
            return None;
        }
        #[cfg(all(test, any(feature = "push", all(feature = "listen", wz_face_places))))]
        self.takes.place_tries.fetch_add(1, Ordering::Relaxed);
        let sent = match self.face_leg(walk.tries, face, at, reached, leg, pass) {
            Ok(None) => return None,
            Ok(Some(sent)) => {
                walk.tries = walk.droppable && !walk.whole;
                sent
            }
            Err(told) => {
                let dropped = self.dropped_on_face(told);
                if walk.whole {
                    return Some(dropped);
                }
                dropped
            }
        };
        walk.failed = sent.or(walk.failed);
        None
    }

    /// What a walk of a publish's faces' legs answers once every face of its set was walked
    /// ([`Self::walk_face_legs`]): the last leg's failure, a drop told behind a waiter where no
    /// leg failed, if either.
    #[cfg(wz_face_writes)]
    #[inline(always)]
    fn walk_ends(&self, walk: &PlaceWalk) -> Option<FanoutError> {
        #[cfg(wz_behind_waiters)]
        if let Some(told) = walk.behind.dropped() {
            self.count_unsent_drop();
            if told && walk.failed.is_none() {
                return Some(FanoutError::HeldConduit);
            }
        }
        walk.failed
    }

    /// [`Self::walk_face_legs`] for the legs of a put sent under its faces' promises, the asking's
    /// and the sending's: one body that calls the leg for both. A put's legs sent with nothing held
    /// are walked in the one body of their pass (`Session::unheld_pass`).
    #[cfg(all(wz_face_places, feature = "push", wz_promises))]
    #[inline(never)]
    pub(super) fn walk_lent_legs(
        &self,
        droppable: bool,
        whole: bool,
        reached: &DroppedOn,
        again: Option<&DroppedOn>,
        leg: &mut LentLeg<'_, C, L>,
    ) -> Option<FanoutError> {
        self.walk_face_legs(droppable, whole, reached, again, leg, &mut ())
    }

    /// The first pass of a droppable publish under `held-publish-drop = every-face`
    /// (`Session::legs_unheld`): dropped on every face where a send waits for room on any face of
    /// the session (`BehindWaiters::judges_whole`), else each face the take that read `reached`
    /// found up, past the first, judged by a try of its send place, as a droppable leg's first pass
    /// tries it (`Self::on_face_legs`), and nothing sent on any. The first is judged last, by the
    /// try its own leg is sent under (`Self::walk_face_legs`), so a publish to one face takes that
    /// face's place once. The faces are those the set's bits name (`Self::set_places`), so a set
    /// of one face is judged by none past it. `Some` of whether the caller is told where it is
    /// dropped, on every face, counted once; `None` where every face past the first takes it.
    #[cfg(all(wz_face_places, wz_drops_whole))]
    pub(super) fn held_past_first(&self, reached: &DroppedOn) -> Option<bool> {
        let mut behind = BehindWaiters::new(true, self.wait_before_drop_us);
        let mut told = None;
        let walked = (!behind.judges_whole(&self.rooms)).then(|| self.set_places(reached));
        let mut first = true;
        for at in walked.into_iter().flatten() {
            let Some(face) = self.direct.store().get(at) else {
                continue;
            };
            if !face.reached_by(reached, at) || core::mem::take(&mut first) {
                continue;
            }
            #[cfg(test)]
            self.takes.rows_walked.fetch_add(1, Ordering::Relaxed);
            #[cfg(all(test, any(feature = "push", all(feature = "listen", wz_face_places))))]
            self.takes.place_tries.fetch_add(1, Ordering::Relaxed);
            while let Lend::Held = face.site.try_lend(|_| ()) {
                match self.behind_held_place(face, at) {
                    Behind::TryAgain => wz_host_sync::spin_loop(),
                    // The place is the session's to wait for: the send that follows waits for it.
                    Behind::WaitForSession => break,
                    Behind::Dropped { told: tells, .. } => {
                        told = Some(tells);
                        break;
                    }
                }
            }
            if told.is_some() {
                break;
            }
        }
        let told = told.or(behind.dropped());
        if told.is_some() {
            self.count_unsent_drop();
        }
        told
    }

    /// How many of the faces the take that read `reached` found up hold the link it found still,
    /// and up still under the session's record of it, read under a take of the session: what tells
    /// a face a publish's pass passed over at a place another sender held, or found no room on,
    /// from one lost since (`Session::nodes_on_faces`). Taken with nothing of the session held.
    #[cfg(all(feature = "publish-targets", wz_promises, wz_face_places))]
    pub(super) fn faces_still_reached(&self, reached: &DroppedOn) -> usize {
        let Some(core) = self.live() else {
            return 0;
        };
        self.direct
            .walked_at()
            .filter(|(at, face)| {
                face.reached_by(reached, *at)
                    && core
                        .0
                        .faces
                        .face(*at)
                        .is_some_and(|place| FaceRec::facts(place).is_some())
            })
            .count()
    }

    /// One pass of the faces' legs of a publish that states an admission retry, whose take read
    /// `reached` (`Self::retry_on_faces`): `offer` on each face that take found up and,
    /// after the first pass, `again` names, its send place held or tried as
    /// [`Self::on_face_legs`] holds or tries it. What each face made of the offer is noted in
    /// `passes`, and a face that had no room is put in `no_room`, the faces the next pass offers
    /// the leg to. The faces' places are numbered by the face table, a set of which lies on the
    /// stack, so two publishes never read each other's. What the last leg that failed came to,
    /// a drop told on a face (`FanoutError::HeldConduit`) only where no other leg failed, else
    /// `Ok(0)`.
    #[cfg(all(
        feature = "push",
        feature = "admission-retry",
        wz_face_places,
        feature = "listen"
    ))]
    pub(super) fn offer_face_legs(
        &self,
        droppable: bool,
        reached: &DroppedOn,
        again: Option<&DroppedOn>,
        no_room: &mut DroppedOn,
        passes: &mut RetryPasses,
        offer: &mut impl FnMut(LinkTxOf<'_, C, L>) -> (Result<usize, FanoutError>, Option<Offered>),
    ) -> Result<usize, FanoutError> {
        let mut outcome = Ok(0);
        for (at, face) in self.direct.walked_at() {
            if !face.reached_by(reached, at) || again.is_some_and(|again| !again.contains(at)) {
                continue;
            }
            #[cfg(all(test, any(feature = "push", all(feature = "listen", wz_face_places))))]
            self.takes.place_tries.fetch_add(1, Ordering::Relaxed);
            let mut offered = None;
            let mut leg = |tx: LinkTxOf<'_, C, L>| {
                let (sent, made) = offer(tx);
                offered = made;
                sent.err()
            };
            let sent = self
                .face_leg(droppable, face, at, reached, &mut leg, &mut ())
                .unwrap_or_else(|told| Some(self.dropped_on_face(told)));
            if let Some(made) = offered {
                passes.note(made);
                if made == Offered::NoRoom {
                    no_room.insert(at);
                }
            }
            // A face's failure outweighs a drop told on another face, which is that face's alone.
            if let Some(Some(error)) = sent {
                if error != FanoutError::HeldConduit || outcome.is_ok() {
                    outcome = Err(error);
                }
            }
        }
        outcome
    }

    /// `leg` on `face`, the face at place `at`, one of the places `reached` names, under a hold of
    /// its send place (`Self::leg_place_of`), a `droppable` one's place tried. `Ok(None)`, with
    /// `leg` not run, while the place holds no parts, or holds a link the take that read `reached`
    /// did not find up; `Err` as `Self::leg_place_of` answers it.
    #[cfg(wz_face_writes)]
    #[inline(always)]
    fn face_leg<P: ?Sized>(
        &self,
        droppable: bool,
        face: &DirectFace<L, C, Abi>,
        at: usize,
        reached: &DroppedOn,
        leg: &mut (impl FaceLeg<C, SinkOf<L>, P> + ?Sized),
        pass: &mut P,
    ) -> Result<Option<Option<FanoutError>>, bool> {
        let Some(mut send) = self.leg_place_of(face, at, droppable)? else {
            return Ok(None);
        };
        // Read with the place held: a link given the place since the take is not the one it found.
        if !face.up_when_read(reached) {
            return Ok(None);
        }
        // Let go of before the send, so the mark is cleared under the hold.
        #[cfg(wz_put_marks)]
        let _put = PutOnRow::enter(&face.words.put_holds);
        Ok(Some(leg.send(
            FaceTx {
                held: Held::Alone {
                    #[cfg(feature = "push")]
                    at,
                    face: &face.words.owes,
                    wire: send.tx().and_then(|tx| tx.wire()),
                },
            },
            pass,
        )))
    }

    /// The send place of `row`, a face's or a group's, at place `at`, held for one leg of a
    /// publish: waited for, but for a `droppable` one, whose place is tried, and while another
    /// holder has it the row is passed over or the place waited for as the queue profile says
    /// (`Self::behind_held_place`). A look at the row's link lends nothing of the place
    /// (`SiteFacts`), as zenoh-pico's read takes no transmit lock to look at its transport, so a
    /// place found held is a transmit lock found taken. `Ok(None)` while the place holds no parts;
    /// `Err` where the leg is dropped on this row, with whether the caller is told.
    // In line: a leg that waits is handed its hold in registers by the one body that takes it
    // (`FaceSite::hold_send`), which an answer of this could not be.
    #[cfg(any(wz_face_writes, all(feature = "push", wz_dial_alone, not(wz_one_link))))]
    #[inline(always)]
    fn leg_place_of<'f>(
        &self,
        row: &'f DirectFace<L, C, Abi>,
        at: usize,
        droppable: bool,
    ) -> Result<Option<DirectSend<'f, L, C, Abi>>, bool> {
        // A place another thread holds is held only where there are other threads, and only a put
        // may be dropped.
        #[cfg(feature = "push")]
        if droppable && <CoopForm as ThreadForm>::OTHER_THREADS {
            return self.tried_place_of(row, at);
        }
        #[cfg(not(feature = "push"))]
        let _ = (at, droppable);
        Ok(row.site.hold_send())
    }

    /// [`Self::leg_place_of`] of a droppable leg beside other threads.
    // Out of line: every droppable leg tries its row's place through this one body.
    #[cfg(all(
        feature = "push",
        any(wz_face_writes, all(wz_dial_alone, not(wz_one_link)))
    ))]
    #[inline(never)]
    fn tried_place_of<'f>(
        &self,
        row: &'f DirectFace<L, C, Abi>,
        at: usize,
    ) -> Result<Option<DirectSend<'f, L, C, Abi>>, bool> {
        loop {
            match row.site.try_hold_send() {
                Lend::Lent(send) => return Ok(Some(send)),
                Lend::Empty => return Ok(None),
                Lend::Held => {}
            }
            match self.behind_held_place(row, at) {
                Behind::TryAgain => wz_host_sync::spin_loop(),
                Behind::WaitForSession => return Ok(row.site.hold_send()),
                Behind::Dropped { told, .. } => return Err(told),
            }
        }
    }

    /// The groups' legs of a publish `put` where each face's leg is sent apart
    /// (`Self::put_on_faces`): each group's row's send place held, as a face's leg holds its
    /// face's, and `put` sent through the send part the place holds, the session's lock not taken.
    /// A droppable put's place is tried, and one another holder has is answered on that row alone
    /// (`Self::behind_held_place`). A row whose place holds no send part yet is passed over, and
    /// so is one outside `reached`, the groups the put's reach takes it to as the take that decided
    /// it read them (`Groups::groups_reached`, `None` for every group). What the groups came to.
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
    ) -> GroupsSent {
        let mut sent = GroupsSent::NONE;
        for (at, row) in self.direct.group_rows() {
            if reached.is_some_and(|reached| !reached.contains(at)) {
                continue;
            }
            let row = self.group_leg(row, at, &put, droppable);
            #[cfg(wz_write_reports)]
            Self::note_group(put, at, row.as_ref());
            if let Some(row) = row {
                sent.and_row(row);
            }
        }
        sent
    }

    /// The group's leg of a publish `put` where the session's transport is its one group
    /// (`Self::put_on_faces`): the row at the group's place, fixed at the open
    /// (`super::GROUP_PLACE`), read with no walk of the rows and no look at a row's kind, and `put`
    /// sent through the send part its place holds, as a face's leg is, the session's lock not
    /// taken (`Self::group_leg`). Nothing is sent where the row's place holds no send part yet, nor
    /// where `reached` leaves the group out. What the group's send came to.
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
    ) -> GroupsSent {
        let at = super::GROUP_PLACE;
        if reached.is_some_and(|reached| !reached.contains(at)) {
            return GroupsSent::NONE;
        }
        let Some(row) = self.direct.get(at) else {
            #[cfg(wz_write_reports)]
            Self::note_group(put, at, None);
            return GroupsSent::NONE;
        };
        let sent = self.group_leg(row, at, &put, droppable);
        #[cfg(wz_write_reports)]
        Self::note_group(put, at, sent.as_ref());
        sent.unwrap_or(GroupsSent::NONE)
    }

    /// `put` on the group whose row `row` lies at place `at`, under a hold of the row's send
    /// place, marked on the row as a put's (`PutOnRow`). A droppable put's place is tried first,
    /// and while another holder has it, the row is passed over or the place waited for as its
    /// holder says (`Self::behind_held_place`); any other put waits for whatever holds the
    /// place now. One body for both, which ends in the one hold of the place. `None`, with nothing
    /// sent, while the place holds no send part of a group.
    // Its one caller, the walk of the rows or the put on the session's one group, takes it in.
    #[cfg(all(wz_face_places, feature = "group"))]
    #[inline(always)]
    fn group_leg(
        &self,
        row: &DirectFace<L, C, Abi>,
        at: usize,
        put: &GroupPut<'_>,
        droppable: bool,
    ) -> Option<GroupsSent> {
        let mut send = match self.leg_place_of(row, at, droppable) {
            Ok(Some(send)) => send,
            Ok(None) => return self.lost_group(row),
            Err(told) => {
                return Some(GroupsSent::row(
                    self.dropped_on_face(told).map_or(Ok(0), Err),
                    false,
                ))
            }
        };
        let group = send.tx()?.group()?;
        // Let go of before the send, so the mark is cleared under the hold.
        let _put = PutOnRow::enter(&row.words.put_holds);
        Some(self.group_leg_held(group, at, put))
    }

    /// What a put comes to on a group's row whose place holds no send part: the loss of the
    /// group's link, told by every put until the group is joined again, as zenoh-pico's put
    /// answers a send its multicast link failed. `None` for a group not joined yet, which lost
    /// nothing, and for a closed session.
    // Out of line: no put on a joined group enters it.
    #[cfg(feature = "group")]
    #[cold]
    #[inline(never)]
    fn lost_group(&self, row: &DirectFace<L, C, Abi>) -> Option<GroupsSent> {
        (row.words.gate.0.link_went() && !self.closed.load(Ordering::Acquire))
            .then(|| GroupsSent::row(Err(FanoutError::LinkLost), false))
    }

    /// `put` sent through `group`, the send part of the group row at place `at`, whose place
    /// the caller holds, with the session's lock not taken: the place is the one reach of the
    /// group's transmit state, and the send part answers whether the group's link is open, so a
    /// group whose session ended is sent nothing (`GroupTx::publish`). Marked at the row's place
    /// while it is sent. A session that closed sends nothing. The
    /// group took the put where its link was open and the send did not fail.
    #[cfg(all(any(wz_face_places, wz_send_lock), feature = "group"))]
    fn group_leg_held(&self, group: &GroupTxOf<L, C>, at: usize, put: &GroupPut<'_>) -> GroupsSent {
        #[cfg(test)]
        self.takes.group_places_held.fetch_add(1, Ordering::Relaxed);
        if self.closed.load(Ordering::Acquire) {
            return GroupsSent::NONE;
        }
        let _sending = SendingOn::enter(&self.sending_on, Holder::Sending(mark_of_place(at)));
        group.publish(put)
    }

    /// `put` on each group's row `reached` names (the groups the take that decided the put read it
    /// reaches, `None` for every group), where the faces share the session's send lock, which the
    /// caller holds with the session's lock let go of (`Session::fan_out_after_take`): each row's
    /// send place waited for, which no other holder has under that lock, and the put sent through
    /// the group's send part (`Self::group_leg_held`), as zenoh-pico writes its multicast
    /// transport under its transmit lock alone. A row whose place holds no group's send part is
    /// passed over. What the groups came to.
    #[cfg(all(wz_send_lock, feature = "group"))]
    pub(super) fn put_on_group_rows_after_take(
        &self,
        put: GroupPut<'_>,
        reached: Option<super::filter_scope::GroupPlaces>,
    ) -> GroupsSent {
        let mut sent = GroupsSent::NONE;
        #[cfg(feature = "multicast-beside-unicast")]
        let rows = self.direct.group_rows();
        #[cfg(not(feature = "multicast-beside-unicast"))]
        let rows = self
            .direct
            .get(super::GROUP_PLACE)
            .map(|row| (super::GROUP_PLACE, row))
            .into_iter();
        for (at, row) in rows {
            if reached.is_some_and(|reached| !reached.contains(at)) {
                continue;
            }
            let Some(mut send) = row.site.hold_send() else {
                let lost = self.lost_group(row);
                #[cfg(wz_write_reports)]
                Self::note_group(put, at, lost.as_ref());
                if let Some(lost) = lost {
                    sent.and_row(lost);
                }
                continue;
            };
            let Some(group) = send.tx().and_then(|tx| tx.group()) else {
                #[cfg(wz_write_reports)]
                Self::note_group(put, at, None);
                continue;
            };
            #[cfg(not(wz_write_reports))]
            sent.and_row(self.group_leg_held(group, at, &put));
            #[cfg(wz_write_reports)]
            {
                let row = self.group_leg_held(group, at, &put);
                Self::note_group(put, at, Some(&row));
                sent.and_row(row);
            }
        }
        sent
    }

    /// Note the group at place `at` in the report of the put `put`, where it states one, as its
    /// leg `sent` came to: a group whose place held no send part yet took nothing of it, as a link
    /// that is down takes nothing.
    #[cfg(all(feature = "group", wz_write_reports))]
    fn note_group(put: GroupPut<'_>, at: usize, sent: Option<&GroupsSent>) {
        if let Some(report) = put.report {
            report.note_group(
                at,
                super::link_sets::group(at),
                sent.map_or(
                    super::link_report::LinkOutcome::NoRoute,
                    GroupsSent::link_outcome,
                ),
            );
        }
    }

    /// `put` on each group's row where the faces share one send place, the session's lock,
    /// which the caller holds (`core`): each row's send place lent by a try, as each face's link
    /// is (`super::send_through`), and the publish marked at the row's place. On the one thread
    /// of the form no other holder has a row's place while this one holds the session. Nothing is
    /// sent to a group whose session ended, nor to one `reach` does not take the put to
    /// (`Groups::groups_reached`), nor to one a kept publish's `skip` passes over. What the
    /// groups came to.
    #[cfg(all(
        wz_one_send_place,
        feature = "group",
        feature = "multicast-beside-unicast",
        any(
            not(wz_send_lock),
            all(feature = "admission-retry", feature = "listen")
        )
    ))]
    pub(super) fn put_on_group_rows_held(
        &self,
        core: &EngineState<L, C, Abi>,
        put: GroupPut<'_>,
        reach: Reach<'_>,
        skip: Option<&DroppedOn>,
    ) -> GroupsSent {
        // A node's router sends its groups the session's puts once it holds them
        // (`Self::route_groups`).
        #[cfg(feature = "router")]
        if self.routes_groups() {
            return GroupsSent::NONE;
        }
        let mut sent = GroupsSent::NONE;
        let reached = core.groups_reached(reach);
        for (at, row) in self.direct.group_rows() {
            sent.and_row(self.group_row_held(core, row, at, put, reached, skip));
        }
        sent
    }

    /// `put` on the group where the faces share one send place and the session's transport is
    /// its one group, whose lock the caller holds (`core`): the row at the group's place, fixed at
    /// the open (`super::GROUP_PLACE`), read with no walk of the rows (`Self::group_row_held`).
    /// What the group's send came to.
    #[cfg(all(
        wz_one_send_place,
        not(wz_send_lock),
        feature = "group",
        not(feature = "multicast-beside-unicast")
    ))]
    pub(super) fn put_on_group_rows_held(
        &self,
        core: &EngineState<L, C, Abi>,
        put: GroupPut<'_>,
        reach: Reach<'_>,
        skip: Option<&DroppedOn>,
    ) -> GroupsSent {
        // As where groups lie beside the links.
        #[cfg(feature = "router")]
        if self.routes_groups() {
            return GroupsSent::NONE;
        }
        let at = super::GROUP_PLACE;
        let Some(row) = self.direct.get(at) else {
            return GroupsSent::NONE;
        };
        self.group_row_held(core, row, at, put, core.groups_reached(reach), skip)
    }

    /// `put` on the group whose row `row` lies at place `at`, with the session's lock held
    /// (`core`): the row's send place lent by a try, as each face's link is
    /// (`super::send_through`), and the publish marked at the row's place. Nothing is sent to a
    /// group whose session ended (its send part answers whether its link was lost,
    /// `group::GroupTx::publish`), nor to one `reached` leaves out (`Groups::groups_reached`), nor
    /// to one a kept publish dropped on, or that joined after the drop, passes over (`skip`). What
    /// the send came to; the group took the put where its link was open and the send did not
    /// fail.
    #[cfg(all(
        wz_one_send_place,
        feature = "group",
        any(
            not(wz_send_lock),
            all(
                feature = "multicast-beside-unicast",
                feature = "admission-retry",
                feature = "listen"
            )
        )
    ))]
    fn group_row_held(
        &self,
        core: &EngineState<L, C, Abi>,
        row: &DirectFace<L, C, Abi>,
        at: usize,
        put: GroupPut<'_>,
        reached: Option<super::filter_scope::GroupPlaces>,
        skip: Option<&DroppedOn>,
    ) -> GroupsSent {
        if group_at(&core.faces, at).is_none()
            || reached.is_some_and(|reached| !reached.contains(at))
        {
            return GroupsSent::NONE;
        }
        #[cfg(all(wz_one_lock, any(feature = "listen", feature = "group")))]
        if skip.is_some_and(|dropped| self.rooms.skips(dropped, at)) {
            return GroupsSent::NONE;
        }
        #[cfg(not(all(wz_one_lock, any(feature = "listen", feature = "group"))))]
        let _ = skip;
        let _sending = SendingOn::enter(&self.sending_on, Holder::Sending(mark_of_place(at)));
        let lent = row.site.try_lend_under(PlaceKey::under(core), |parts| {
            let group = parts.tx().group()?;
            #[cfg(test)]
            self.takes.group_places_held.fetch_add(1, Ordering::Relaxed);
            Some(group.publish(&put))
        });
        match lent {
            Lend::Lent(Some(sent)) => sent,
            Lend::Empty => self.lost_group(row).unwrap_or(GroupsSent::NONE),
            _ => GroupsSent::NONE,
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
        self.live()
            .map(|held| groups_of(&held.0.faces).joins().map(GroupFace::told).sum())
            .unwrap_or_default()
    }

    /// `f` on the session's state where the dial role's face is the only face: its send place
    /// held, then the session's lock, both let go of as the hold drops (`Self::hold_dial`), and
    /// `f` run in the caller's own body, so an operation costs what it would with the session's
    /// lock alone, and the hold's one call. `None` once the session is closed.
    #[cfg(not(any(feature = "listen", feature = "group", wz_send_lock)))]
    #[inline(always)]
    pub(super) fn live_on_link<U>(
        &self,
        f: impl FnOnce(&mut EngineState<L, C, Abi>, LinkTxOf<'_, C, L>) -> U,
    ) -> Option<U> {
        // Matched where `Self::hold_dial` wrote it, not moved out of its `Option`: each
        // operation's body would otherwise copy the whole hold into a frame of its own.
        let mut held = self.hold_dial();
        let (core, tx) = held.as_mut()?.parts();
        Some(f(core, tx))
    }

    /// The session's lock alone, where it keeps every value a link is lent (`wz_one_lock`): the
    /// face's place is a flag that lock keeps, which a send under it lends the link by a try of
    /// (`FaceTx::held_wire`), so no place is taken before the session, as a send of another
    /// thread would find the flag held outside the lock that keeps it. `None` once the session is
    /// closed.
    #[cfg(all(not(any(feature = "listen", feature = "group")), wz_one_lock))]
    #[inline(never)]
    fn hold_dial(&self) -> Option<DialHeld<'_, L, C, Abi>> {
        let core = self.live()?;
        Some(DialHeld {
            core: ManuallyDrop::new(core),
            send: ManuallyDrop::new(None),
            #[cfg(wz_dial_wire)]
            wire: None,
        })
    }

    /// The dial role's send place, held by a hold that waits for another send that holds it
    /// now, then the session's lock: what an operation holds where that face is the only face.
    /// A place that holds no link is not held. `None` once the session is closed, the place let
    /// go of first.
    // Out of line: every operation but a publish holds the face through this one body.
    #[cfg(wz_dial_alone)]
    #[inline(never)]
    fn hold_dial(&self) -> Option<DialHeld<'_, L, C, Abi>> {
        let mut send = self.direct.dial().site.hold_send();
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

    /// A publish's leg where the dial role's face is the only face and the session's lock keeps
    /// every value a link is lent (`wz_one_lock`): `leg` takes the session its own way and lends
    /// the face's link by a try of its place under it, as each send of an operation does
    /// (`Self::hold_dial`). What the leg came to. The place is a flag kept under the session's
    /// lock, which no publish finds held before it takes that lock, so none is dropped at it and
    /// `_dropped` is never asked.
    #[cfg(all(
        feature = "push",
        all(not(any(feature = "listen", feature = "group")), wz_one_lock)
    ))]
    #[inline(always)]
    pub(super) fn on_faces(
        &self,
        _droppable: bool,
        leg: impl FnOnce(LinkTxOf<'_, C, L>) -> Result<usize, FanoutError>,
        _dropped: impl FnOnce(bool) -> Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        leg(FaceTx { wire: None })
    }

    /// A publish's leg where the dial role's face is the only face, sent as every send that waits
    /// for room with nothing held is (`Self::until_room`), within the put's own wait
    /// (`SendWait`), dropped once that wait is spent when `droppable`: `leg` under a hold of
    /// the face's send place, its link asked for room once with no wait (`RoomAsk::Tries`), the
    /// place let go of before a wait for the room the link had none of, and the leg made again
    /// once the wait is spent, the link then asked as one whose wait was spent
    /// (`RoomAsk::Spent`). `leg` is told whether its pass is the first. A refusal for want of
    /// room is no outcome of the leg's, which the next pass makes; a sender that waits for no
    /// room (`Self::waits_for_no_room`) is refused a put that may not be dropped
    /// (`FanoutError::NoRoom`). What the last leg came to. A place that holds no link sends
    /// nothing, and a face whose place holds no wire is handed `leg` as it is, which answers for
    /// itself.
    ///
    /// A droppable put's first pass, where other threads send, is dropped as its queue profile
    /// drops it behind another holder, before anything of the session is taken: on a face a wait
    /// ahead of it stands on (`BehindWaiters`), or at a place another send holds
    /// (`Self::behind_held_place`), a look at the link lending nothing of the place, as
    /// `Self::leg_place_of` reads it, so a place found held is a transmit lock found taken; what
    /// `dropped` answers, handed whether its caller is told. A pass after it is of a put that
    /// waits, and takes the place as a blocking one does.
    #[cfg(all(feature = "push", wz_dial_alone, not(wz_one_link)))]
    pub(super) fn on_dial_unheld(
        &self,
        droppable: bool,
        mut leg: impl FnMut(LinkTxOf<'_, C, L>, bool) -> Result<usize, FanoutError>,
        dropped: impl FnOnce(bool) -> Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        let face = self.direct.dial();
        let sender = self.chain_sender();
        let wait = SendWait::of(droppable);
        let mut dropped = Some(dropped);
        let mut pass = |spent: bool, again: Option<&Again>, no_room: &mut DroppedOn| {
            let first_pass = again.is_none();
            let mut send = |tx: LinkTxOf<'_, C, L>| -> Result<usize, FanoutError> {
                // The face another send's wait for its room stands ahead of this one on is one
                // with no room (`Self::passes_over`), unless its link keeps this send's chain.
                let alone = tx.alone_wire();
                if self.passes_over(0, again, || {
                    alone.is_some_and(|alone| alone.actions.keeps_chain_for(sender))
                }) {
                    no_room.insert(0);
                    return Ok(0);
                }
                let Some(alone) = alone else {
                    return leg(tx, first_pass);
                };
                // The way is named under the face's place, which every send on the link takes,
                // and named back before the place is let go of.
                let before = alone.actions.set_room_ask(if spent {
                    wz_session_core::session_actions::RoomAsk::Spent
                } else {
                    wz_session_core::session_actions::RoomAsk::Tries
                });
                let named = alone.actions.set_chain_sender(sender);
                // A refusal before this leg was another send's.
                let _ = alone.actions.take_room_refused();
                let kept = alone.actions.kept_chain_sent(sender);
                let sent = leg(tx, first_pass);
                let refused = alone.actions.take_room_refused();
                if refused {
                    wait.kept(kept, alone.actions.kept_chain_sent(sender));
                }
                alone.actions.set_chain_sender(named);
                alone.actions.set_room_ask(before);
                if refused {
                    no_room.insert(0);
                    return Ok(0);
                }
                sent
            };
            // A send waits ahead of this one only where there are other threads.
            #[cfg(wz_behind_waiters)]
            if droppable && first_pass && <CoopForm as ThreadForm>::OTHER_THREADS {
                let mut behind = BehindWaiters::new(true, self.wait_before_drop_us);
                if behind.drops(&self.rooms, self.held_drop, 0) {
                    let told = behind.dropped().unwrap_or(false);
                    return dropped.take().map_or(Ok(0), |dropped| dropped(told));
                }
            }
            // The dial role's face is at the first place.
            let mut held = match self.leg_place_of(face, 0, droppable && first_pass) {
                Ok(Some(held)) => held,
                Ok(None) => return Ok(0),
                Err(told) => return dropped.take().map_or(Ok(0), |dropped| dropped(told)),
            };
            let _put = PutOnRow::enter(&face.words.put_holds);
            send(FaceTx {
                wire: held.tx().and_then(|tx| tx.wire()),
            })
        };
        let mut no_room = DroppedOn::none(0);
        let made = pass(false, None, &mut no_room);
        self.until_room(
            0,
            &wait,
            (made, no_room),
            super::room_wait::EachPass::new(&mut pass),
            |_| {
                self.count_unsent_drop();
                Err(FanoutError::NoRoom)
            },
        )
    }

    /// `put` on the dial role's face, the one face of a session one thread runs, under a hold of
    /// the face's send place, run once: what it answered, and whether the link refused its send
    /// for want of room. Nothing runs beside the send, so its link waits for its room in place
    /// within the put's deadline (`SessionRuntime::LINKS_WAIT_FOR_ROOM`), asked as one that waits
    /// (`RoomAsk::Waits`), and the session settles the put's congestion once that wait is spent: a
    /// chain goes on within it fragment by fragment, nothing kept for the sender to come back for.
    /// A sender that waits for no room (`Self::waits_for_no_room`) asks once (`RoomAsk::Tries`),
    /// and a refusal is its caller's to settle. A place that holds no link is handed to `put` as
    /// one whose link has no wire, which decides the put and sends it nowhere.
    #[cfg(all(feature = "push", wz_one_link))]
    #[inline(always)]
    pub(super) fn on_dial<U>(&self, put: impl FnOnce(LinkTxOf<'_, C, L>) -> U) -> (U, bool) {
        use wz_session_core::session_actions::RoomAsk;

        let mut held = self.direct.dial().site.hold_send();
        let tx = FaceTx {
            wire: held
                .as_mut()
                .and_then(|held| held.tx())
                .and_then(|tx| tx.wire()),
        };
        let Some(alone) = tx.alone_wire() else {
            return (put(tx), false);
        };
        // The way is named under the face's place, which every send on the link takes, and named
        // back before the place is let go of.
        let actions = &alone.actions;
        #[cfg(not(wz_in_place))]
        let tries = self.waits_for_no_room();
        // Where every send ends in its call the reader's waits too.
        #[cfg(wz_in_place)]
        let tries = false;
        let before = actions.set_room_ask(if tries {
            RoomAsk::Tries
        } else {
            RoomAsk::Waits
        });
        // A refusal before this put was another send's. One that waits is settled by its send.
        #[cfg(not(wz_in_place))]
        let _ = actions.take_room_refused();
        let answered = put(tx);
        let refused = cfg!(not(wz_in_place)) && actions.take_room_refused();
        actions.set_room_ask(before);
        (answered, refused)
    }

    /// `f` on the session's state where an operation writes no plan and takes more than the dial
    /// role's face: `f` runs in the caller's own body under the session's lock alone, as
    /// zenoh-pico's operations run under its one transmit lock, and each send of `f` lends its
    /// face's link by a try of the face's place (`super::send_through`), one face at a time, no
    /// place held across faces, whether the faces share the session's lock as their one place
    /// (`wz_one_send_place`) or each keeps its own (`Held::Each`). On the one thread of the form
    /// no other holder has a face's place while this one holds the session: a send never waits
    /// behind a read's step, which holds no face's place, and a callback, which the read hands out
    /// with the session free, runs no operation inside another. A face with no link is passed over
    /// by its try, as no send is owed a face with no link. `None` once the session is closed.
    #[cfg(any(wz_one_send_place, all(wz_face_places, not(wz_plans))))]
    #[inline(always)]
    pub(super) fn live_on_link<U>(
        &self,
        f: impl FnOnce(&mut EngineState<L, C, Abi>, LinkTxOf<'_, C, L>) -> U,
    ) -> Option<U> {
        let mut guard = self.live_to_send()?;
        Some(f(
            &mut guard.0,
            FaceTx {
                #[cfg(wz_one_send_place)]
                every: PhantomData,
                #[cfg(wz_face_places)]
                held: Held::Each,
            },
        ))
    }

    /// A hold of no face's place, for legs that tell nothing (`Legs::untold`): what the
    /// program's undeclaration on a session a step ended holds of the faces, which sends nothing
    /// through it. Where the dial role's face is the only one it holds no wire, so it lends no
    /// link by itself.
    pub(super) fn unheld_tx(&self) -> LinkTxOf<'_, C, L> {
        FaceTx {
            #[cfg(wz_face_places)]
            held: Held::Deciding,
            #[cfg(wz_dial_wire)]
            wire: None,
            #[cfg(not(any(wz_face_places, wz_dial_wire)))]
            every: PhantomData,
        }
    }

    /// The hold of every face a holder of the session's lock sends through outside a publish's
    /// leg, where the faces share one send place: the send of the publishes kept for the session's
    /// other faces (`Session::send_handed_now`), and a put's under the session's send lock
    /// (`Session::put_on_faces`), each face's link lent by a try of its place.
    #[cfg(any(
        all(
            feature = "push",
            any(
                all(wz_one_lock, any(feature = "listen", feature = "group")),
                wz_send_lock
            )
        ),
        all(wz_send_lock, wz_in_place)
    ))]
    pub(super) fn every_face(&self) -> LinkTxOf<'_, C, L> {
        FaceTx { every: PhantomData }
    }

    /// A publish's one leg where the faces share one send place: `leg` takes the session's lock
    /// its own way and reaches every face that is up and every group the session joined, each
    /// face's link lent by a try of its place, as zenoh-pico's put
    /// writes every peer's socket under its one transmit lock
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_mutex_lock(`). What the
    /// leg came to. A droppable publish is never held behind another send: on the one thread of
    /// the form nothing else holds the session or a face's place while it is called, so nothing is
    /// dropped at a place and `_dropped` is never asked.
    // Inlined whole: a publish's path is the one a message takes each time.
    #[cfg(all(feature = "push", all(wz_one_send_place, not(wz_send_lock))))]
    #[inline(always)]
    pub(super) fn on_faces(
        &self,
        _droppable: bool,
        leg: impl FnOnce(LinkTxOf<'_, C, L>) -> Result<usize, FanoutError>,
        _dropped: impl FnOnce(bool) -> Result<usize, FanoutError>,
    ) -> Result<usize, FanoutError> {
        leg(FaceTx { every: PhantomData })
    }

    /// What a droppable publish does on `row`, the row at place `at` of a face or a group, whose
    /// send place it found held. Behind a publish's send, or the program's kept transmit hold
    /// (`DirectFace::put_holds`), it is answered by the queue profile, as below. Behind any other
    /// holder, one of the session's own (a read's look or step, a placing, an operation's leg, an
    /// ask of a group's members, a leave), which lets go once its work is done, it waits for the
    /// place to be let go of, as a publish behind a step waits for the session (`Holder::Step`):
    /// such a hold is no congestion, and no publish is dropped behind it however long it takes.
    ///
    /// Behind a send, by the queue profile's `held_drop`, with nothing of the session held
    /// (`LinkRooms::for_held_place`): pico's drops it on the face at once and tells the caller, as
    /// pico's put fails when its try of the transmit lock finds it held; zenoh's asks the face's
    /// link for room within `wait_before_drop`, tries the place again once the link took room and
    /// drops the publish on the face, untold, when it took none. A face that names no wait for its
    /// room is waited for. A build without the held-conduit wait (`tx-held-wait`) answers either
    /// profile as pico's. Where the faces share one send place no publish finds a face's held.
    #[cfg(wz_put_marks)]
    fn behind_held_place(&self, row: &DirectFace<L, C, Abi>, at: usize) -> Behind<DroppedOn> {
        #[cfg(test)]
        self.takes.puts_found_held.fetch_add(1, Ordering::Relaxed);
        // The try that found the place held read its lock's word, which the last holder's let-go
        // released: the fence makes the mark that holder cleared before it let go seen here, so a
        // mark read set is that of a send that held the place since the try. A send that took the
        // place and has not marked it yet is read as the session's own hold and waited for, as
        // briefly as its send.
        crate::atomic::fence(Ordering::Acquire);
        if !row.words.put_holds.load(Ordering::Relaxed) {
            return Behind::WaitForSession;
        }
        self.rooms
            .for_held_place(self.held_drop, at, self.wait_before_drop_us)
            .behind()
    }

    /// What a droppable publish's leg answers once it is dropped on a face whose send place
    /// another holder has, counted as the transport's drop as a drop behind the session is: a leg
    /// the one take of the session decided, its filter asked there. The dial role's face alone is
    /// tried before the session is taken, so its drop is answered by its caller (`Self::on_faces`).
    #[cfg(wz_face_writes)]
    fn dropped_on_face(&self, told: bool) -> Option<FanoutError> {
        #[cfg(feature = "transport-stats")]
        self.unsent_drops.fetch_add(1, Ordering::Relaxed);
        told.then_some(FanoutError::HeldConduit)
    }

    /// When the earliest face is next due, as a read's wait reads it and as the rows hold it, in
    /// their read halves and their links' words.
    #[cfg(all(test, feature = "std", any(feature = "listen", feature = "group")))]
    pub(crate) fn faces_due_waited_and_held(&self) -> (u64, u64) {
        let held = self
            .direct
            .iter()
            .map(|face| self.row_due_us(face))
            .min()
            .unwrap_or(u64::MAX);
        (self.rows_due_us(), held)
    }

    /// When the one face is next due, as a read's wait under its slot hands it the session, and
    /// as its row's read half holds it.
    #[cfg(all(test, feature = "std", not(any(feature = "listen", feature = "group"))))]
    pub(crate) fn faces_due_waited_and_held(&self) -> (u64, u64) {
        let face = self.direct.dial();
        self.with_slot(face, |_| {
            (self.row_due_us(face), face.words.read.due.earliest_us())
        })
    }

    /// How many places of the session's table of faces hold a link or a dial under way
    /// (`super::links_held`).
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn links_held(&self) -> usize {
        super::links_held(&self.lock_called().0)
    }

    /// Where the engine reads the policies and the limits the session runs under, and where the
    /// link of each of its faces reads them.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "local-queryable"
    ))]
    pub(crate) fn settings_read(&self) -> (SettingsAt, std::vec::Vec<SettingsAt>) {
        let own = {
            let held = self.lock_called();
            (
                &raw const *held.0.engine.policy,
                &raw const *held.0.engine.limits,
            )
        };
        let of_links = self
            .turned()
            .filter_map(|face| {
                face.site
                    .lend(|parts| {
                        parts.tx.wire().map(|wire| {
                            let params = &wire.actions.params;
                            (&raw const *params.policy, &raw const *params.limits)
                        })
                    })
                    .flatten()
            })
            .collect();
        (own, of_links)
    }

    /// The rows of the session's face table, and the faces of them a read turns: the dial
    /// role's and each past it whose row holds a face (`Self::turned`).
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn direct_faces(&self) -> (usize, usize) {
        (self.direct.len(), self.turned().count())
    }

    /// The first row of the face table: the dial role's of a session that dials.
    #[cfg(all(test, feature = "std"))]
    fn first_row(&self) -> &DirectFace<L, C, Abi> {
        self.direct
            .get(0)
            .expect("the session dials, or a face took its first place")
    }

    /// Have the face of the first row looked at by the next read, though it rests: its rest mark
    /// let go of and its life's entry armed at once (`Self::arm_life`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "push",
        feature = "app-transport"
    ))]
    pub(crate) fn look_at_the_first_face_next(&self) {
        let face = self.first_row();
        self.direct.set_rests(face, false);
        self.arm_life(face, 0);
    }

    /// Have the life of each face a read turns looked at by the next read: its row's entry armed at
    /// once (`Self::arm_life`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "push",
        feature = "listen",
        not(feature = "threads")
    ))]
    pub(crate) fn arm_every_life(&self) {
        for face in self.turned() {
            self.arm_life(face, 0);
        }
    }

    /// Have the dial role's life looked at by the next read: its entry armed at once
    /// (`Self::arm_life`).
    #[cfg(all(test, feature = "std", not(any(feature = "listen", feature = "group"))))]
    pub(crate) fn arm_the_dial_roles_life(&self) {
        self.arm_life(self.direct.dial(), 0);
    }

    /// Whether the open's wait for the dial role is over (`Self::open_links`).
    #[cfg(all(test, feature = "std", not(any(feature = "listen", feature = "group"))))]
    pub(crate) fn opened_its_dial_role(&self) -> bool {
        self.dial_opened.load(Ordering::Acquire)
    }

    /// Whether the walk's reads off each face a read turns (`owed::OwesMark::owes`,
    /// `DirectFace::owes_told`) answer as the looks by its place (`Self::face_owes`,
    /// `Self::told_owes`), with nothing owed and with the face's marks set as owing, each set
    /// back after, and whether the face read off itself as owing is so: how many reads were
    /// asked, how many agreed, and whether a place past the table's rows, which holds no face,
    /// is looked at as owing.
    #[cfg(all(test, feature = "std", any(wz_owes_answers, not(wz_told_at_once))))]
    pub(crate) fn face_reads_agree(&self) -> (usize, usize, bool) {
        let (mut asked, mut agreed) = (0, 0);
        let mut ask = |by_face: bool, by_place: bool| {
            asked += 1;
            agreed += usize::from(by_face == by_place);
        };
        for face in self.turned() {
            for owing in [false, true] {
                #[cfg(wz_owes_answers)]
                {
                    let word = if owing { owed::OwesMark::KEPT_FINAL } else { 0 };
                    let was = face.words.owes.replace(word);
                    ask(face.words.owes.owes(), self.face_owes(face.words.row));
                    ask(face.words.owes.owes(), owing);
                    // A put's leg reads it off the face the walk holds (`FaceTx::owes_first`).
                    #[cfg(all(
                        feature = "push",
                        wz_face_places,
                        wz_behind_waiters,
                        feature = "queryable"
                    ))]
                    {
                        let tx: LinkTxOf<'_, C, L> = FaceTx {
                            held: Held::Alone {
                                at: face.words.row,
                                face: &face.words.owes,
                                wire: None,
                            },
                            #[cfg(not(any(feature = "listen", feature = "group")))]
                            wire: None,
                        };
                        ask(tx.owes_first(), self.face_owes(face.words.row));
                    }
                    face.words.owes.replace(was);
                }
                #[cfg(not(wz_told_at_once))]
                {
                    let was = face.owes_told();
                    let _ = face.words.owes.tell_told(owing);
                    ask(face.owes_told(), self.told_owes(face.words.row));
                    ask(face.owes_told(), owing);
                    let _ = face.words.owes.tell_told(was);
                }
            }
        }
        let past = self.direct.len();
        let mut past_owes = false;
        #[cfg(wz_owes_answers)]
        {
            past_owes |= self.face_owes(past);
        }
        #[cfg(not(wz_told_at_once))]
        {
            past_owes |= self.told_owes(past);
        }
        (asked, agreed, past_owes)
    }

    /// Whether the read of the face at `at` left what it writes to the holder of the face's place,
    /// as it last told its facts (`ReadFacts::waits_for_place`).
    #[cfg(all(
        test,
        feature = "std",
        wz_place_waits,
        not(wz_dial_alone),
        feature = "push",
        any(
            wz_runtime_link_owes,
            all(
                feature = "interest-answer",
                feature = "queryable",
                feature = "model",
                debug_assertions
            )
        )
    ))]
    pub(crate) fn face_waits_for_place(&self, at: usize) -> bool {
        let face = self.direct.get(at).expect("a row of the face table");
        face.site.facts().read().waits_for_place
    }

    /// Have the dial role's facts say its link waits for another link's receive buffer, as its read
    /// tells them where the pool is held.
    #[cfg(all(test, feature = "std", any(feature = "listen", feature = "group")))]
    pub(crate) fn dial_waits_for_buffer(&self) {
        let facts = self.first_row().site.facts();
        let mut told = facts.read();
        told.waits_for_buffer = true;
        facts.tell(told);
    }

    /// Have the dial role's facts give a wait no entry its link's input ends, as a link that waits
    /// in a loop of its own tells them where it is placed (`PlacedLink::new`).
    #[cfg(all(test, feature = "std", any(feature = "listen", feature = "group")))]
    pub(crate) fn dial_gives_no_entry(&self) {
        self.first_row().site.facts().tell_wait(None);
    }

    /// Ask the dial role's link to end, as a close of it does, and wake no read.
    #[cfg(all(test, feature = "std", any(feature = "listen", feature = "group")))]
    pub(crate) fn end_dial_unwoken(&self) {
        self.first_row().words.owes.ask_end();
    }

    /// Write each face what it is owed, its list too, under one take of the session with its place
    /// tried, and answer how many links hold their other sends back once each face's place was let go of
    /// and before the faces are noted again (`Self::note_owing`): what a put that takes a place and
    /// nothing of the session, a prepared one, finds there.
    #[cfg(all(test, feature = "gossip", feature = "push", wz_plans))]
    pub(crate) fn held_behind_a_write_of_all_owed(&self) -> Option<usize> {
        let mut live = self.live()?;
        let core = &mut live.0;
        for at in core.owing_faces().places() {
            let _ = self.direct.get(at)?.try_lend_actions(|actions| {
                let _ = core.tell_owed(at, None, &super::replay::Reach::Lent(actions), None);
            });
        }
        let holds = self
            .direct
            .iter()
            .filter(|face| {
                matches!(
                    face.try_lend_actions(|actions| actions.sends_held()),
                    Lend::Lent(true)
                )
            })
            .count();
        let _ = self.note_owing(core);
        Some(holds)
    }

    /// Take the debt of the declarations off the first face a read turns, as a read's take of the
    /// face's word does, have the tables owe that face, and note the faces owing
    /// (`Self::note_owing`) twice: whether the first set the face's bit again, how many reads the
    /// two woke, and whether, once the tables owe the face nothing, the next note clears its bit.
    /// `None` where no face is turned or the session is gone.
    #[cfg(all(test, feature = "std", not(wz_told_at_once)))]
    pub(crate) fn told_noted_after_a_take(&self) -> Option<(bool, usize, bool)> {
        let face = self.turned().next()?;
        let at = face.words.row;
        let mut live = self.live()?;
        let core = &mut live.0;
        let _ = self.note_owing(core);
        let _ = face.words.owes.tell_told(false);
        tables_mut(&mut core.app).owe_face(at);
        let before = self.takes.told_wakes.load(Ordering::SeqCst);
        let _ = self.note_owing(core);
        let set = face.owes_told();
        let _ = self.note_owing(core);
        let woke = self.takes.told_wakes.load(Ordering::SeqCst) - before;
        tables_mut(&mut core.app).owes_nothing(at);
        let _ = self.note_owing(core);
        Some((set, woke, !face.owes_told()))
    }

    /// Stand the face at place `at` as one whose link the reader owes a refused Request's Final
    /// (`owing`), or as one owed nothing, as a test stands it there.
    #[cfg(all(test, feature = "std", wz_owes_answers, wz_push_runs))]
    pub(crate) fn stand_owing(&self, at: usize, owing: bool) {
        let word = if owing { owed::OwesMark::KEPT_FINAL } else { 0 };
        self.direct
            .get(at)
            .expect("the place holds a face")
            .words
            .owes
            .replace(word);
    }

    /// Whether each row of the session's face table rests (`ReadHalf::marks`), the dial role's
    /// first: a row not made yet rests as a row past the dial role's does from its making.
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
            .map(|face| face.is_none_or(|face| face.words.read.marks.rests()))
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
            .map(|held| {
                groups_of(&held.0.faces)
                    .joins()
                    .map(GroupFace::at)
                    .collect()
            })
            .unwrap_or_default();
        (rows, places)
    }

    /// The due of the first group's row as a read's wait reads it off the row, and when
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
        let row = face.words.read.due.earliest_us();
        let rejoin = self
            .live()
            .and_then(|held| match held.0.faces.get(at)?.life.phase() {
                LinkPhase::Backoff { until_us } => Some(until_us),
                _ => None,
            });
        Some((row, rejoin))
    }

    /// The due of the first group's row as a read's wait reads it off the row, on the
    /// session's clock in microseconds, in either form of the engine's calls: what a test of a
    /// send that leaves the row due reads, a send the socket refused with its frame held
    /// (`multicast-send-hold`). `None` with no group's row.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "multicast-send-hold"
    ))]
    pub(crate) fn group_row_due_us(&self) -> Option<u64> {
        let (_, face) = self.direct.group_rows().next()?;
        Some(face.words.read.due.earliest_us())
    }

    /// The rows of the read slots' table whose slot holds a group's session, and the places of the
    /// session's groups in its face table, each in order.
    #[cfg(all(test, feature = "std", feature = "group", feature = "app-transport"))]
    pub(crate) fn group_rows_and_places(&self) -> (Vec<usize>, Vec<usize>) {
        let rows = self
            .direct
            .slots()
            .enumerate()
            .filter_map(|(at, face)| {
                let held = face?.try_slot()?;
                let in_row = held.0.rx().group().is_some();
                in_row.then_some(at)
            })
            .collect();
        let places = self
            .live()
            .map(|held| {
                groups_of(&held.0.faces)
                    .joins()
                    .map(GroupFace::at)
                    .collect()
            })
            .unwrap_or_default();
        (rows, places)
    }

    /// Whether the dial role's face lies in the engine's own place, the faces' table inline there,
    /// rather than in a row lent from the session's arena or made in an allocation of its own.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn dial_row_lies_in_the_engine(&self) -> bool {
        let engine = core::ptr::from_ref(self) as usize;
        let dial = core::ptr::from_ref(self.first_row()) as usize;
        (engine..engine.saturating_add(core::mem::size_of::<Self>())).contains(&dial)
    }

    /// The rows a read walks (`PumpRows::walked`): the dial role's, and each past it up to the
    /// last that holds a face.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        any(
            all(feature = "query", feature = "queryable", feature = "threads"),
            all(
                feature = "push",
                feature = "connectivity",
                wz_joins_apart,
                wz_face_places,
                debug_assertions
            )
        )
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
        self.read_as_task_of(self.run_now())
    }

    /// The read task's read of the run of read tasks `run` (`ReaderBody::run`), made on the
    /// caller's thread as [`Self::read_as_task`] makes it.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn read_as_task_of(&self, run: usize) -> Result<(), SessionClosed> {
        #[cfg(wz_leaders)]
        if !self.sole_reader {
            return self.lead_on_task(run);
        }
        let mut seat = self
            .seat
            .sit(self)
            .expect("the test's thread is the session's one reader");
        self.read_on_task(&mut seat, run)
    }

    /// The mark a stop of the read task makes on the engine's run (`Session::stop_reader`),
    /// alone, with no thread to join: the run it ended.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn end_reader_run(&self) -> usize {
        self.end_run()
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
        // Under the session's lock, so no hold writes a word while they are read.
        let _core = self.lock();
        let words = self
            .direct
            .walked()
            .filter(|face| face.site.facts().read().established)
            .map(|face| wz_session_core::due_word::wait_due_ms(&face.words.due_word.0))
            .collect();
        words
    }

    /// Leave the due word of each established link to be read anew, as a send that moves one of
    /// its timers leaves it.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "connectivity",
        not(wz_owners)
    ))]
    pub(crate) fn leave_due_words_stale(&self) {
        for face in self.direct.walked() {
            if face.site.facts().read().established {
                // The lend's mark, above the value's 48 bits, stays, so the link writes on.
                let word = &face.words.due_word.0;
                let mark = word.load(Ordering::Acquire) >> 48 << 48;
                word.store(
                    mark | wz_session_core::due_word::DUE_READ_ANEW,
                    Ordering::Release,
                );
            }
        }
    }

    /// Tell each row whose link is up whether that link holds input, as the row's read tells it.
    #[cfg(all(test, feature = "std", feature = "listen", feature = "push"))]
    pub(crate) fn tell_input_held(&self, holds_input: bool) {
        for face in self.direct.walked() {
            let facts = face.site.facts();
            let told = facts.read();
            if told.established {
                facts.tell(wz_runtime_coop::faces::ReadFacts {
                    holds_input,
                    ..told
                });
            }
        }
        // Only a read in the seat tells them else.
        self.stirred.stir();
    }

    /// Until when the first row whose link is up rests, as its turn reads it with its life due at
    /// `life_us` (`Self::rests_until`), its due put back after; `None` with no link up.
    #[cfg(all(test, feature = "std", feature = "listen", feature = "push"))]
    pub(crate) fn up_row_rests_until(&self, life_us: u64) -> Option<u64> {
        self.direct
            .walked()
            .find(|face| face.site.facts().read().established)
            .map(|face| {
                let life = &face.words.read.due.life;
                let kept_us = life.at_us();
                life.set(life_us);
                let until_us = self.rests_until(face);
                life.set(kept_us);
                until_us
            })
    }

    /// When the rows are next due as a wait reads them (`Self::rows_due_us`), the due each row's
    /// link word holds and the earliest of the rows' entries, on the session's clock in
    /// microseconds (`u64::MAX` for a row whose link is not established, and for none). The last
    /// two are read under the session's lock so no hold writes either meanwhile; the first takes a
    /// row's read slot where its word is stale, which comes before that lock.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn rows_wait_and_link_dues_us(&self) -> (u64, Vec<u64>, u64) {
        let waited = self.rows_due_us();
        let _core = self.lock();
        let dues = self
            .direct
            .walked()
            .map(|face| face.word_due_us(self.epoch_us))
            .collect();
        let entries = self
            .direct
            .walked()
            .map(|face| face.words.read.due.earliest_us())
            .min()
            .unwrap_or(NEVER);
        (waited, dues, entries)
    }

    /// The session's own due as one hold leaves it, from what it is read off (the bookkeeping's
    /// due and the timers'), and as the read task reads it back from the word that hold's let-go
    /// wrote (`SessionDue`), with the epoch the word counts from; all on the session's clock in
    /// microseconds, the read-back `None` for a look owed at once.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "ticker"
    ))]
    pub(crate) fn session_due_left_and_read_us(&self) -> (u64, Option<u64>, u64) {
        let left_us = {
            let held = self.lock();
            let core = &held.0;
            core.engine.ledger.next_due_us().min(core.own_timers_us())
        };
        (left_us, self.due.due_us(self.epoch_us), self.epoch_us)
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
        let core = self.lock();
        let mut records = 0;
        let faces = &core.0.faces;
        let all = faces.placed().all(|(at, record)| {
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
        // Under the session's lock, so no hold writes a word while they are read.
        let _core = self.lock();
        self.direct
            .walked()
            .map(|face| wz_session_core::due_word::wait_due_ms(&face.words.due_word.0))
            .collect()
    }

    /// Where the pump of the row `row` lies, and whether the row holds any of its link's
    /// receive (the pump, what its steps are handed, the gate's handle on the link), read with the
    /// row's read slot held: `None` past the table or for a row not made yet.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn row_receive(&self, row: usize) -> Option<(Option<usize>, bool)> {
        let face = self.direct.get(row)?;
        Some(self.with_slot(face, |slot| {
            let pump = pump_of(slot).map(|pump| core::ptr::from_ref(pump) as usize);
            let holds = records_of(slot).is_some() || slot.rx().placed.is_some();
            (pump, holds)
        }))
    }

    /// When each row of the face table is next due as its timers and its link's word hold it, in the
    /// order of the places, `u64::MAX` for a row due never or not made yet.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn row_dues(&self) -> Vec<u64> {
        self.direct
            .slots()
            .map(|face| face.map_or(u64::MAX, |face| self.row_due_us(face)))
            .collect()
    }

    /// Each departed face's place the table keeps for what it still owes, read under the
    /// session's lock alone, as a callback the session's hand-out calls may read it.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        feature = "liveliness"
    ))]
    pub(crate) fn departed_places(&self) -> Vec<DepartedPlace> {
        let core = self.lock();
        let faces = &core.0.faces;
        faces
            .placed()
            .filter(|(_, place)| place.told.departed)
            .map(|(at, _)| DepartedPlace {
                at,
                link_held: faces
                    .face(at)
                    .is_some_and(|face| !matches!(face.link, Link::Idle)),
                facts_held: faces
                    .face(at)
                    .is_some_and(|face| face.facts.get().is_some()),
                gate_live: self
                    .direct
                    .get(at)
                    .is_some_and(|row| row.words.gate.0.is_live()),
            })
            .collect()
    }

    /// How many reads wait for the reader's seat now (`seat::ReaderSeat::waiting`).
    #[cfg(all(
        test,
        feature = "std",
        wz_leaders,
        feature = "listen",
        feature = "query",
        feature = "queryable"
    ))]
    pub(crate) fn reads_waiting_for_the_seat(&self) -> u32 {
        self.seat.waiting()
    }

    /// Whether the lock at `at` is one of the session's own: its seat, its send lock or its lock,
    /// which lie in the session, or a read slot or a send place, which lie in its rows.
    #[cfg(all(
        test,
        feature = "std",
        debug_assertions,
        any(
            feature = "push",
            feature = "listen",
            wz_initial_final,
            all(feature = "driven-reader", wz_owners)
        )
    ))]
    pub(crate) fn owns_lock(&self, at: usize) -> bool {
        fn holds<T>(value: &T, at: usize) -> bool {
            let from = core::ptr::from_ref(value) as usize;
            (from..from.saturating_add(core::mem::size_of::<T>())).contains(&at)
        }
        holds(self, at) || self.direct.slots().flatten().any(|row| holds(row, at))
    }

    /// How many sits were made in the reader's seat (`seat::ReaderSeat::sits_made`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    ))]
    pub(crate) fn sits_in_the_seat(&self) -> usize {
        self.seat.sits_made()
    }

    /// Wake the session's reads as a change of its own would (`Session::reader_wake`): the read
    /// that waits in its pass ends its wait, and a test whose reads wait for input past its end
    /// ends them so.
    #[cfg(all(
        test,
        feature = "std",
        wz_leaders,
        feature = "listen",
        feature = "query",
        feature = "queryable"
    ))]
    pub(crate) fn wake_reads(&self) {
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
    }

    /// How many faces are quiet (`Self::face_quiet`).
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
            .filter(|face| face.words.read.marks.kind() == RowKind::Face && Self::face_quiet(face))
            .count()
    }

    /// How many faces hold a link whose end a step took (`owed::OwesMark::end_link`) that no look has
    /// read yet: a look lets such a face go.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads",
        not(wz_owners)
    ))]
    pub(crate) fn faces_ended_unlooked(&self) -> usize {
        self.direct
            .walked()
            .filter(|face| {
                face.words.read.marks.kind() == RowKind::Face && face.words.owes.word().link_ended()
            })
            .count()
    }

    /// How many legs a publish's walk of the faces hands out, and how many faces that are up
    /// those legs reach between them: where each face's leg is sent apart, the walk of the faces a
    /// take found up (`Self::faces_reached`, `Self::on_face_legs`); elsewhere the walk
    /// `Self::on_faces` makes, or, where the dial role's face is the only face, the pass
    /// `Self::on_dial_unheld` makes, the one hold `Self::on_dial` makes where one thread runs.
    #[cfg(all(feature = "push", all(test, feature = "std")))]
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
                        // Every other leg reaches every face.
                        #[cfg(not(wz_face_places))]
                        {
                            let _ = (tx, wire);
                            true
                        }
                    })
                    .count();
                reached.set(reached.get() + up);
            }
            Ok(0)
        };
        #[cfg(wz_face_places)]
        {
            let faces =
                self.faces_reached_on(wz_session_core::link_restriction::LinkRestriction::Any);
            let _ = self.on_face_legs(
                false,
                &faces,
                None,
                &mut |tx: LinkTxOf<'_, C, L>| leg(tx).err(),
                &mut (),
            );
        }
        #[cfg(all(not(wz_face_places), not(wz_send_lock), not(wz_dial_alone)))]
        let _ = self.on_faces(false, leg, |_| Ok(0));
        #[cfg(wz_send_lock)]
        let _ = leg(self.every_face());
        #[cfg(all(wz_dial_alone, not(wz_one_link)))]
        let _ = self.on_dial_unheld(false, |tx: LinkTxOf<'_, C, L>, _| leg(tx), |_| Ok(0));
        #[cfg(wz_one_link)]
        let _ = self.on_dial(leg);
        (legs.get(), reached.get())
    }

    /// The faces a take of a publish limited to `links` reaches now (`Self::faces_reached`):
    /// what a test hands [`Self::legs_of_take`], none where the session is closed.
    #[cfg(all(
        wz_reached_faces,
        all(test, feature = "std", any(wz_face_places, wz_send_lock))
    ))]
    pub(crate) fn faces_reached_on(
        &self,
        links: wz_session_core::link_restriction::LinkRestriction,
    ) -> DroppedOn {
        let links = wz_session_core::link_restriction::RowLinks::keeping(links);
        self.live().map_or(DroppedOn::none(0), |core| {
            self.faces_reached(&core.0, Reach::new(links, None))
        })
    }

    /// How many legs the walk of the faces a take read as `reached` hands out now
    /// (`Self::on_face_legs`).
    #[cfg(all(wz_reached_faces, all(test, feature = "std", wz_face_places)))]
    pub(crate) fn legs_of_take(&self, reached: &DroppedOn) -> usize {
        self.legs_of_pass(reached, None)
    }

    /// How many legs a pass of the walk over the faces a take read as `reached` hands out now,
    /// offered again to `again` where a pass before chose them (`Self::on_face_legs`).
    #[cfg(all(wz_reached_faces, all(test, feature = "std", wz_face_places)))]
    pub(crate) fn legs_of_pass(&self, reached: &DroppedOn, again: Option<&DroppedOn>) -> usize {
        let legs = core::cell::Cell::new(0);
        let _ = self.on_face_legs(
            false,
            reached,
            again,
            &mut |_: LinkTxOf<'_, C, L>| {
                legs.set(legs.get() + 1);
                None
            },
            &mut (),
        );
        legs.get()
    }

    /// How many legs the walk of the faces a take read as `reached` hands out now where every
    /// face shares the session's send lock: the walk a put's legs are sent by after its take, or
    /// its first pass where they are sent by passes.
    #[cfg(all(
        wz_reached_faces,
        wz_send_legs,
        all(test, feature = "std", wz_send_lock)
    ))]
    pub(crate) fn legs_of_take(&self, reached: &DroppedOn) -> usize {
        /// A leg that counts the faces it is sent to and sends nothing.
        struct Counted<'c>(&'c core::cell::Cell<usize>);
        impl<C: ClockSource + 'static, D: ?Sized + DynSink> LegAfterTake<C, D> for Counted<'_> {
            fn send_on(
                &self,
                _at: usize,
                _actions: &LinkActions<C, D>,
                _how: wz_session_core::face_send::FaceSend,
                _sender: u64,
            ) -> LegSent {
                self.0.set(self.0.get() + 1);
                LegSent::of(None, LegFate::Took)
            }
        }
        let legs = core::cell::Cell::new(0);
        let send = self.send_held();
        #[cfg(wz_in_place)]
        let _ = self.write_lane(&Counted(&legs), reached, &SendWait::of(false), send);
        #[cfg(not(wz_in_place))]
        let fan = Fan {
            how: wz_session_core::face_send::FaceSend::Probe,
            #[cfg(feature = "push")]
            droppable: false,
            again: None,
            no_room: None,
            sender: self.chain_sender(),
            wait: None,
        };
        #[cfg(not(wz_in_place))]
        let _ = self.legs_after_take(&Counted(&legs), fan, reached);
        #[cfg(not(wz_in_place))]
        drop(send);
        legs.get()
    }

    /// Whether a reader sits in the session's seat with the session's lock free, read by a try of
    /// that lock, so a caller is answered while another thread holds it.
    #[cfg(all(
        test,
        feature = "std",
        wz_leaders,
        feature = "listen",
        feature = "query",
        feature = "queryable"
    ))]
    pub(crate) fn seat_is_taken_with_the_lock_free(&self) -> bool {
        self.try_lock().is_some() && self.seat.seated()
    }

    /// Whether no face's send place is held now: a try of each finds no holder.
    #[cfg(all(
        test,
        feature = "std",
        wz_leaders,
        feature = "listen",
        feature = "query",
        feature = "queryable"
    ))]
    pub(crate) fn send_places_are_free(&self) -> bool {
        // As [`Self::send_place_is_free`] marks its look.
        let _under = crate::form::rank_tried(HoldRank::SendLock);
        self.direct.iter().all(|face| {
            let tried = face.site.try_lend_under(PlaceKey::unlocked(), |_| ());
            !matches!(tried, Lend::Held)
        })
    }

    /// Whether the one link's send place is free now: a try of it finds no holder.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn send_place_is_free(&self) -> bool {
        #[cfg(wz_one_lock)]
        let core = self.lock();
        #[cfg(wz_one_lock)]
        let key = PlaceKey::under(&core.0);
        #[cfg(not(wz_one_lock))]
        let key = PlaceKey::unlocked();
        // Marked as a hold of the send lock, which the place is taken under where the faces share
        // it: no send runs beside this look.
        let _under = crate::form::rank_tried(HoldRank::SendLock);
        !matches!(
            self.first_row().site.try_lend_under(key, |_| ()),
            Lend::Held
        )
    }

    /// Run `held` while this thread holds the send place of the dial role's face, as a send holds
    /// it: what a test of a publish that finds that place held runs beside one. `None`, with
    /// `held` not run, while the place holds no link. Compiled where its test runs: a debug
    /// build on `std`'s locks, which keeps the bar `held` runs under, whose place is a lock of
    /// its own (not the one-lock form's flag, which only the session's lock keeps).
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        debug_assertions,
        wz_dial_alone
    ))]
    pub(crate) fn holding_the_dial_send_place<U>(&self, held: impl FnOnce() -> U) -> Option<U> {
        let face = self.first_row();
        let send = face.site.hold_send()?;
        #[cfg(wz_put_marks)]
        let put = PutOnRow::enter(&face.words.put_holds);
        // A wait on the place this thread holds would never end: `held` runs barred from a wait
        // on a face, so such a wait fails at once (`FacePlace::lend`).
        let answer = {
            let _bar = wz_runtime_coop::sync::NoFaceWait::enter();
            held()
        };
        #[cfg(wz_put_marks)]
        drop(put);
        drop(send);
        Some(answer)
    }

    /// [`Self::holding_the_dial_send_place`], the place held as the session's own holders hold
    /// it (a read's look or step), unmarked as a publish's: what a test of a publish that finds
    /// such a hold runs beside one.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        feature = "push",
        debug_assertions,
        wz_dial_alone
    ))]
    pub(crate) fn holding_the_dial_send_place_as_its_read<U>(
        &self,
        held: impl FnOnce() -> U,
    ) -> Option<U> {
        let send = self.first_row().site.hold_send()?;
        let answer = {
            let _bar = wz_runtime_coop::sync::NoFaceWait::enter();
            held()
        };
        drop(send);
        Some(answer)
    }

    /// Run `held` while this thread holds the send place of the face at row `at` of the face
    /// table, as a send holds it, after the session's send lock where the faces share it: what a
    /// test of a publish that finds one face's place held runs beside one. `None`, with `held` not run, past the table or while the place holds no link.
    /// Compiled where its tests run (`tests::listen`, `tests::multilink_join`): a debug build on
    /// `std`'s locks, which keeps the bar `held` runs under.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        feature = "listen",
        any(
            all(feature = "query", feature = "queryable"),
            all(wz_joins_apart, feature = "connectivity")
        ),
        debug_assertions,
        any(wz_face_places, all(feature = "interest-answer", wz_place_waits))
    ))]
    pub(crate) fn holding_the_send_place_of<U>(
        &self,
        at: usize,
        held: impl FnOnce() -> U,
    ) -> Option<U> {
        let face = self.direct.get(at)?;
        #[cfg(wz_send_lock)]
        let _lock = self.send_held();
        let send = face.site.hold_send()?;
        #[cfg(wz_put_marks)]
        let put = PutOnRow::enter(&face.words.put_holds);
        // A wait on the place this thread holds would never end: `held` runs barred from a wait
        // on a face, so such a wait fails at once (`FacePlace::lend`).
        let answer = {
            let _bar = wz_runtime_coop::sync::NoFaceWait::enter();
            held()
        };
        #[cfg(wz_put_marks)]
        drop(put);
        drop(send);
        Some(answer)
    }

    /// [`Self::holding_the_send_place_of`], the place held as the session's own holders hold it
    /// (a read's look or step), unmarked as a publish's: what a test of a publish that finds such
    /// a hold runs beside one. `held` runs under the same bar, which bars this thread alone.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "push",
        debug_assertions,
        wz_face_places
    ))]
    pub(crate) fn holding_the_send_place_of_as_its_read<U>(
        &self,
        at: usize,
        held: impl FnOnce() -> U,
    ) -> Option<U> {
        let face = self.direct.get(at)?;
        let send = face.site.hold_send()?;
        let answer = {
            let _bar = wz_runtime_coop::sync::NoFaceWait::enter();
            held()
        };
        drop(send);
        Some(answer)
    }

    /// Run `held` while this thread holds the send place of the first group's row, as a send to the
    /// group holds it, after the session's send lock where the faces share it: what a test of a
    /// reply a group's read makes while another holder has the place runs beside one. `None`, with
    /// `held` not run, while the session joined no group or the row's place holds no group's send
    /// part yet. `held` runs with no bar on a wait for a face's place, unlike
    /// `Self::holding_the_send_place_of`'s: it may ask another engine, whose places are then taken
    /// as any caller's are, from a thread of its own where the faces share a send lock, which no
    /// thread waits for under a place. Not in the one-lock form, whose places are flags only the
    /// session's lock keeps.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        feature = "group",
        feature = "app-transport",
        not(wz_one_lock)
    ))]
    pub(crate) fn holding_the_group_place<U>(&self, held: impl FnOnce() -> U) -> Option<U> {
        let (_, row) = self.direct.group_rows().next()?;
        #[cfg(wz_send_lock)]
        let _lock = self.send_held();
        let send = row.site.hold_send()?;
        #[cfg(wz_put_marks)]
        let put = PutOnRow::enter(&row.words.put_holds);
        let answer = held();
        #[cfg(wz_put_marks)]
        drop(put);
        drop(send);
        Some(answer)
    }

    /// Run `held` while this thread holds the send place of the first group's row as the
    /// session's own holders hold it (a read's look or step), unmarked as a put's: what a test of
    /// a put that finds such a hold runs beside one. As `Self::holding_the_group_place`
    /// otherwise.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        feature = "group",
        feature = "app-transport",
        wz_face_places
    ))]
    pub(crate) fn holding_the_group_place_as_its_read<U>(
        &self,
        held: impl FnOnce() -> U,
    ) -> Option<U> {
        let (_, row) = self.direct.group_rows().next()?;
        let send = row.site.hold_send()?;
        let answer = held();
        drop(send);
        Some(answer)
    }

    /// Make the one wait a run of a group's step's reads makes in the group's receive
    /// (`DirectSink::waits`) as a read that steps the session's first group makes it: the group's read
    /// slot held, its pump lent to the read's hand, which holds the session's lock as a step's
    /// hand does, and `waiting` run in place of the receive's wait. What `waiting` came to;
    /// `None` where the session holds no group's session or another read holds the row's slot.
    /// Compiled where its reader is: `tests::group`.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        feature = "group",
        feature = "app-transport"
    ))]
    pub(crate) fn waiting_in_a_group_run<U>(&self, waiting: impl FnOnce() -> U) -> Option<U> {
        let (_, row) = self.direct.group_rows().next()?;
        let mut held = row.try_slot()?;
        let (rx, records) = held.0.parts_mut();
        let (true, RowRecords::Group(records)) =
            (rx.group().is_some_and(|pump| pump.holds_session()), records)
        else {
            return None;
        };
        // SAFETY: the sink hands what is left whenever it is asked (`DirectSink::hand_asked`), and
        // the row's read slot, held here, keeps its room from every other walk.
        #[cfg(feature = "queryable")]
        let mut asked = unsafe { AskPlace::under_walk(row.body.ask_room()) };
        let mut sink = DirectSink::group(
            self,
            #[cfg(any(wz_owes_answers, feature = "interest-answer", wz_place_waits))]
            row,
            records,
            #[cfg(feature = "query")]
            0,
            #[cfg(feature = "queryable")]
            &mut asked,
            Some(self.lock()),
        );
        sink.waits();
        let came_to = waiting();
        sink.let_go();
        Some(came_to)
    }

    /// Step the session's first group by one run of waits in its receive, a datagram read after
    /// each (`Self::step_group`), `wait` run in place of each: whether the receive holds a
    /// datagram after it, the run ending where it answers none. `None` where the session holds no
    /// group's session or another read holds the row's slot. Compiled where its reader is:
    /// `tests::group`.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        feature = "group",
        feature = "app-transport"
    ))]
    pub(crate) fn reading_a_group_run(&self, wait: impl FnMut() -> bool + 'static) -> Option<()> {
        let (_, row) = self.direct.group_rows().next()?;
        let mut held = row.try_slot()?;
        let now_us = held
            .0
            .rx()
            .group()
            .filter(|pump| pump.holds_session())
            .map(|pump| pump.clock().now_us())?;
        super::group::GROUP_WAIT.set(Some(alloc::boxed::Box::new(wait)));
        self.step_group(
            row,
            &mut held.0,
            core::num::NonZeroUsize::MIN,
            now_us,
            now_us.saturating_add(5_000_000),
        );
        super::group::GROUP_WAIT.set(None);
        Some(())
    }

    /// Stage `count` replies that `reply` makes on each group the session joined, with no step of
    /// the session between them: each written onto the group's stage under the group row's send
    /// place, held as every writer of a group's replies holds it, with no wait for the socket.
    /// Compiled where its readers are: the tests of a full group's drops, in both forms of the
    /// engine's calls (`tests::group_congested`, `transport-stats`).
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "transport-stats"
    ))]
    pub(crate) fn stage_group_replies(
        &self,
        count: usize,
        reply: impl Fn() -> wz_session_core::owned_send::OwnedSend,
    ) {
        for (_, row) in self.direct.group_rows() {
            let turn = self.place_turn();
            let mut send = row.site.hold_send_under(turn.key());
            let tx = send.as_mut().and_then(|send| send.tx());
            if let Some(group) = tx.and_then(|tx| tx.group()) {
                for _ in 0..count {
                    group.stage_reply(&reply());
                }
            }
        }
    }

    /// The replies the session's groups dropped, summed (`GroupFace::reply_drops`): what a test of a
    /// reply the socket refused reads, to tell an answer owed from one dropped.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "multicast-send-hold"
    ))]
    pub(crate) fn group_drops(&self) -> usize {
        self.live().map_or(0, |held| {
            groups_of(&held.0.faces)
                .joins()
                .map(GroupFace::reply_drops)
                .sum()
        })
    }

    /// Whether a Final is left in its query's row to be sent again (`Self::send_answers_owed`):
    /// what a test of a Final made while another holder has a group's place waits for before it
    /// reads what went out.
    #[cfg(all(
        test,
        feature = "std",
        feature = "group",
        feature = "app-transport",
        feature = "multicast-send-hold",
        feature = "queryable"
    ))]
    pub(crate) fn finals_left_unsent(&self) -> bool {
        self.plane.with_holds(|holds| holds.has_unsent())
    }

    /// `f` on what an operation holds as it decides what it sends: where each face keeps its own
    /// place and the build writes plans, the session's lock and no face's place, as the decision
    /// into a plan holds (`Self::begin_plan`); else the hold `Self::live_on_link` takes.
    #[cfg(all(test, feature = "std"))]
    pub(super) fn as_an_operation<U>(
        &self,
        f: impl FnOnce(&mut EngineState<L, C, Abi>, LinkTxOf<'_, C, L>) -> U,
    ) -> Option<U> {
        #[cfg(all(wz_face_places, wz_plans))]
        {
            let mut held = PlanHeld(self.live()?);
            let (core, tx) = held.parts();
            Some(f(core, tx))
        }
        #[cfg(not(all(wz_face_places, wz_plans)))]
        self.live_on_link(f)
    }

    /// How many faces that are up an operation reaches through the wire its hold of their place
    /// holds, and how many by a try of their own place.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn faces_reached_by_an_operation(&self) -> (usize, usize) {
        self.as_an_operation(|core, tx| {
            core.up_wires_at().fold((0, 0), |(held, tried), (_, wire)| {
                if tx.held_wire(&wire).flatten().is_some() {
                    (held + 1, tried)
                } else {
                    (held, tried + 1)
                }
            })
        })
        .unwrap_or((0, 0))
    }

    /// Whether an operation runs now (`Self::as_an_operation`): `false` once the session is
    /// closed.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn an_operation_runs(&self) -> bool {
        self.as_an_operation(|_, _| ()).is_some()
    }

    /// Inside an operation, how many faces whose place holds a link a try of their place finds
    /// held, and how many it finds free.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn places_held_by_an_operation(&self) -> (usize, usize) {
        self.as_an_operation(|core, _| self.places_tried(PlaceKey::under(core)))
            .unwrap_or((0, 0))
    }

    /// How many faces' send places a try finds held, and how many it finds free with a link.
    #[cfg(all(test, feature = "std"))]
    fn places_tried(&self, key: PlaceKey<'_>) -> (usize, usize) {
        self.direct.iter().fold((0, 0), |(held, free), face| {
            match face.site.try_lend_under(key, |_| ()) {
                Lend::Held => (held + 1, free),
                Lend::Lent(()) => (held, free + 1),
                Lend::Empty => (held, free),
            }
        })
    }

    /// Run `with` while the caller's thread holds the session's lock, then answer how many faces'
    /// send places a try under that hold finds held, and how many it finds free with a link: what
    /// a test of the one-lock form reads of the places another thread took meanwhile.
    #[cfg(all(test, feature = "std", feature = "queryable", wz_one_lock))]
    pub(crate) fn places_under_the_session(&self, with: impl FnOnce()) -> (usize, usize) {
        let core = self.lock();
        with();
        self.places_tried(PlaceKey::under(&core.0))
    }

    /// Send what the reader owes the link at place `at` (`Self::send_owed_at`), as the read does
    /// beside the program's calls: what a test of the order of the locks runs on a thread.
    #[cfg(all(test, feature = "std", feature = "queryable", wz_one_lock))]
    pub(crate) fn sends_owed_at(&self, at: usize) {
        self.send_owed_at(at);
    }

    /// Keep `to` in its face's mark (`owed::OwedAnswers::keep_refused`), as the read does beside
    /// the program's calls: what a test of the order of the locks runs on a thread.
    #[cfg(all(test, feature = "std", feature = "queryable", wz_one_lock))]
    pub(crate) fn keeps_refused(&self, to: wz_session_core::query_plane::UnsentFinal) {
        let face = self.direct.get(to.place()).expect("the Final's row");
        self.answers_owed.keep_refused(&face.words.owes, to, false);
    }

    /// The generation of the link the row at `at` holds, zero for none, and whether a Final of a
    /// query that came in under each of `of` goes on that link: what a test reads of the judgement a
    /// send of what a face is owed makes (`DirectFace::answers_unsent`).
    #[cfg(all(test, feature = "std", wz_owes_answers))]
    pub(crate) fn answers_on_link(&self, at: usize, of: [u64; 2]) -> (u64, [bool; 2]) {
        let face = self.direct.get(at).expect("the face's row");
        let goes = of.map(|generation| {
            face.answers_unsent(&wz_session_core::query_plane::UnsentFinal::of(
                generation,
                7,
                at,
                wz_session_core::sample::QosLevel::DEFAULT,
            ))
        });
        (face.generation(), goes)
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
        wz_face_places
    ))]
    pub(crate) fn places_held_now(&self) -> usize {
        self.direct
            .iter()
            .filter(|face| matches!(face.site.try_lend(|_| ()), Lend::Held))
            .count()
    }

    /// Close each row at the close, in the reader's seat, unless a reader sits in it: a reader of
    /// another thread closes them as it stands up (`Self::hand_over_close`), and a read whose
    /// callback closed the session at its end (`Self::read_ends`). Whether the seat was free and the
    /// rows are closed. A place a send holds is
    /// emptied by that send as it lets go (`DirectFace::drop_link`). Where reads lead and follow
    /// each other, a face whose slot a read's step holds with the seat free is passed over: that
    /// read lets it go once its step is done (`Self::read_ends`), and a close from a callback
    /// inside the step would otherwise wait for its own thread.
    // Out of line where a reader's stand-up reaches it beside the close.
    #[cfg_attr(feature = "threads", inline(never))]
    pub(super) fn let_go_link(&self) -> bool {
        // Paired with the fence of a reader's stand-up (`seat::Seated`), and of a read's end
        // where reads lead (`Self::read_ends`): either this sit finds the seat free, or that
        // reader reads the session closed.
        #[cfg(feature = "threads")]
        let seat = self.seat.sit_after_a_mark(self);
        #[cfg(not(feature = "threads"))]
        let seat = self.seat.sit(self);
        let Some(_seat) = seat else {
            return false;
        };
        let _ = self.let_go_links();
        #[cfg(all(test, feature = "std"))]
        if let Some(run) = self.takes.seated_let_go.take() {
            run(wz_capi_port::SessionDrive::as_any(self));
        }
        true
    }

    /// [`Self::let_go_link`] at the close, which gave the peers of its links `left_us`
    /// microseconds to be read to their ends, naught where none is left to read: a reader of another
    /// thread found in the seat holds the rows' read slots, so it alone reads them, as it stands up
    /// (`Self::hand_over_close`), and the close waits for it that long. A reader that did not come
    /// back by then, in a callback of the program's, is told the time is over and lets the links go
    /// with no wait once it stands up: until then their sockets stay open, and nothing it reads is
    /// freed under it. A close from inside a callback, or made by the thread that sits in the seat,
    /// gives no time: it waits for no reader, which may be the one it runs in (`Self::read_ends`). Where an executor's
    /// driver reads the session still, which a close from inside a callback alone leaves so, the
    /// links are the driver's to let go of, with no thread waiting for their peers
    /// (`Self::driven_close`): the callback runs on a worker those peers may need.
    #[cfg(all(feature = "threads", any(feature = "listen", feature = "group")))]
    pub(crate) fn let_go_link_by(&self, mut left_us: u64) {
        #[cfg(feature = "driven-reader")]
        if self.driven_read_armed() {
            return;
        }
        while !self.let_go_link() && left_us > 0 {
            let look_us = left_us.min(READER_LOOK_US);
            super::sleep_us(look_us);
            left_us = left_us.saturating_sub(look_us);
            if left_us == 0 {
                self.closed.expire();
            }
        }
    }

    /// What a reader does once it stood up from the seat, with nothing of the session held: on a
    /// session its close released, the rows are closed here (`Self::let_go_link`). The close marks
    /// the session released and then tries the seat, and a reader clears the seat's mark and then
    /// reads that word, a fence between the two on either side: so either the close found the seat
    /// free, or this reader reads the session released. A session closed and not released yet is
    /// left to its close, which tries the seat after; one ended by its links and not closed is
    /// left to the read that ended it (`Self::read_ends`). A read, a driven reader's wait and a
    /// wait's due stand up through it; the read task stops before the close tries the seat, and a
    /// close from inside a read is that read's to finish (`Self::read_ends`). A row closed already
    /// is closed again to no effect, as a read's end on a closed session closes it again.
    #[cfg(feature = "threads")]
    #[inline]
    pub(super) fn hand_over_close(&self) {
        if self.closed.released(Ordering::Acquire) {
            cold_path();
            #[cfg(feature = "driven-reader")]
            if self.driven_read_armed() {
                return;
            }
            self.let_go_link();
        }
    }

    /// One turn of an executor's driver over a session that is closed: every row is let go of whose
    /// slot is free (`Self::close_row`), a link a close ended once its peer was read to its end, a
    /// read of what each peer sent made with no wait (`SessionDatagramLink::read_out_turn`), so the
    /// turn gives its thread back whatever a peer does. `None` once no row holds a link; else what
    /// the next turn waits on, each handed to `put`, and for how long: the peers' input, up to the
    /// first due of the links, and the session's wake, which a close under way rings once it
    /// released the session, and an owner once its turn let go of a face
    /// (`Self::tell_driver_of_the_close`). `now_us` is the time since the first of these turns.
    #[cfg(feature = "driven-reader")]
    pub(super) fn driven_close(&self, now_us: u64, put: &mut dyn FnMut(LinkWait)) -> Option<u64> {
        // The wake is made quiet before the rows are looked at, so one rung after a row was found
        // held ends the wait this turn asks for.
        let wake = {
            let held = self.lock_called();
            held.0
                .engine
                .wake
                .as_ref()
                .map(wz_runtime_coop::session_drive::SessionWake::on)
                .map(LinkWait::input)
        };
        if let Some(wake) = wake {
            self.rooms.waits().wait(&[wake], 0);
        }
        // Without a wake, or beside a link that names no wait, the rows are looked at again at the
        // tick a read-out waits.
        let look_us = wz_runtime_coop::session_drive::READ_OUT_TICK_US;
        let mut left_us = None::<u64>;
        let mut owed = |us: u64| left_us = Some(left_us.map_or(us, |left| left.min(us)));
        let seat = self.seat.sit_after_a_mark(self);
        if seat.is_none() {
            // Nothing rings the wake as another reader stands up.
            owed(look_us);
        } else if self.closed.closes(Ordering::Acquire) {
            owed(wake.map_or(look_us, |_| NO_STEP_BOUND_US));
        } else {
            #[cfg(any(feature = "listen", feature = "group"))]
            let now_us = if self.closed.expired() {
                u64::MAX
            } else {
                now_us
            };
            for face in self.direct.iter() {
                #[cfg(wz_leaders)]
                let Some(mut held) = face.try_slot() else {
                    owed(wake.map_or(look_us, |_| NO_STEP_BOUND_US));
                    continue;
                };
                #[cfg(not(wz_leaders))]
                let mut held = face.hold_slot();
                if let Some(pump) = pump_of(&held.0) {
                    if let wz_runtime_coop::session_drive::CloseTurn::Reads { due_us } =
                        pump.link().read_out_turn(now_us)
                    {
                        let on = pump.link().input_wait();
                        owed(
                            due_us
                                .saturating_sub(now_us)
                                .min(on.map_or(look_us, |_| u64::MAX)),
                        );
                        if let Some(on) = on {
                            put(LinkWait::input(on));
                        }
                        continue;
                    }
                }
                let _ = self.close_row(face, &mut held.0);
            }
        }
        let left_us = left_us?;
        if let Some(wake) = wake {
            put(wake);
        }
        Some(left_us)
    }

    /// Wake an executor's driver that reads the closed session still: a close released it, or an
    /// owner's turn of one of its faces is over, and the rows left are the driver's to let go of
    /// (`Self::driven_close`).
    #[cfg(feature = "driven-reader")]
    pub(super) fn tell_driver_of_the_close(&self) {
        if let Some(waker) = &self.reader_wake {
            waker.wake_by_ref();
        }
    }

    /// Sit in the reader's seat on the calling thread for `f`, then stand up as a read does
    /// (`Self::hand_over_close`): the reader a test of a close made while the seat is taken holds.
    #[cfg(all(
        test,
        feature = "std",
        feature = "threads",
        feature = "listen",
        feature = "connectivity"
    ))]
    pub(crate) fn sit_as_reader<T>(&self, f: impl FnOnce() -> T) -> T {
        let seat = self.seat.sit(self).expect("the seat is free");
        let out = f();
        drop(seat);
        self.hand_over_close();
        out
    }

    /// End the session as a move of its links does (`Self::end_with_links`) and let its links go in
    /// the reader's seat as the read that finds it so does (`Self::read_ends`), the links the move
    /// left standing among them.
    #[cfg(all(
        test,
        feature = "std",
        feature = "push",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        wz_send_lock,
        wz_in_place
    ))]
    pub(crate) fn end_with_links_and_walk_them(&self) {
        let _seat = self.seat.sit(self).expect("the seat is free");
        self.end_with_links();
        self.let_go_links_released();
    }

    /// Run `f` on the session's one reassembly Router with the time now on the epoch its chains
    /// are staged on, of a session whose policy rejoins in Routers (`reassembly-router` on): what
    /// a test of the chains the session's read ends stages its chain in and reads them by. Uncounted as a take and as a reading of the session's clock.
    #[cfg(all(test, feature = "std", feature = "reassembly-router"))]
    pub(crate) fn with_chain_router<T>(
        &self,
        f: impl FnOnce(&mut SessionReassembly, u64) -> T,
    ) -> T {
        let now_ms = {
            let core = self.lock();
            core.0
                .engine
                .session_time
                .ms_at(core.0.engine.clock.now_us())
        };
        self.with_slot(self.first_row(), |slot| f(router_of(slot), now_ms))
    }

    /// Run `f` on `face`'s read part with its read slot held between reads, waited for as a read
    /// holds it.
    #[cfg(all(
        test,
        feature = "std",
        any(
            feature = "reassembly-router",
            not(any(feature = "listen", feature = "group")),
            all(
                feature = "listen",
                any(
                    feature = "push",
                    all(feature = "query", feature = "queryable", feature = "threads")
                )
            )
        )
    ))]
    fn with_slot<T>(
        &self,
        face: &DirectFace<L, C, Abi>,
        f: impl FnOnce(&mut RowRead<L, C, Abi>) -> T,
    ) -> T {
        let mut held = face.hold_slot();
        f(&mut held.0)
    }

    /// The units the link of the face at row `row` dispatched so far, by the path they took, read
    /// with the face's read slot held: `None` past the table or for a face holding no link.
    #[cfg(all(test, feature = "std", feature = "listen", feature = "push"))]
    pub(crate) fn face_rx_paths(
        &self,
        row: usize,
    ) -> Option<wz_session_core::unicast_rx::RxPathCounts> {
        let face = self.direct.get(row)?;
        self.with_slot(face, |slot| {
            pump_of(slot).map(|pump| pump.receive().path_counts())
        })
    }

    /// Run `f` on the reassembly Router of the face at row `row` of the face table, with the time
    /// now on the epoch its chains are staged on, as `Self::with_chain_router` does on the dial
    /// role's: uncounted as a take and as a reading of the session's clock. `None` past the table.
    /// Where `f` brought the chains' deadline nearer, the face's pump is made due at once and its
    /// reader woken, the seat's or its owner's, as a fragment its link brought would leave it: the
    /// walk that steps it counts the deadline in the pump's due (`Self::walk`), which an owner
    /// of a quiet face reads in no other way.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "reassembly-router"
    ))]
    pub(crate) fn with_face_chain_router<T>(
        &self,
        row: usize,
        f: impl FnOnce(&mut SessionReassembly, u64) -> T,
    ) -> Option<T> {
        let face = self.direct.get(row)?;
        let now_ms = {
            let core = self.lock();
            core.0
                .engine
                .session_time
                .ms_at(core.0.engine.clock.now_us())
        };
        let (out, staged) = self.with_slot(face, |slot| {
            let before_ms = slot.rx().chains_due_ms();
            let out = f(router_of(slot), now_ms);
            (out, slot.rx().chains_due_ms() < before_ms)
        });
        if staged {
            face.words.read.due.pump.lower(0);
            #[cfg(any(feature = "listen", feature = "group"))]
            self.stirred.stir();
            #[cfg(feature = "threads")]
            if let Some(waker) = &self.reader_wake {
                waker.wake_by_ref();
            }
            #[cfg(wz_owners)]
            self.wake_owner(row);
        }
        Some(out)
    }

    /// The row each face of the face table answers it lies at, in the table's order, read with
    /// nothing of the face held; `None` for a row whose face is not made yet.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "reassembly-router"
    ))]
    pub(crate) fn face_rows(&self) -> alloc::vec::Vec<Option<usize>> {
        self.direct
            .slots()
            .map(|face| face.map(DirectFace::at))
            .collect()
    }

    /// How many faces of the face table, but the one at row `row`, find a Router lent where
    /// their pumps look for one while the face at `row` lends its own there for a step: each
    /// face's read slot taken as a read takes it, uncounted. `None` past the table.
    #[cfg(all(
        test,
        feature = "std",
        feature = "listen",
        feature = "reassembly-router"
    ))]
    pub(crate) fn faces_lent_beside(&self, row: usize) -> Option<usize> {
        let face = self.direct.get(row)?;
        Some(self.with_slot(face, |slot| {
            // The cell borrowed shared: the handle the row's pump holds on it
            // (`LinkRx::placing`) writes it while it is lent.
            let LinkRx {
                ref mut router,
                ref lend,
                ..
            } = *slot.rx_mut();
            let router = router
                .as_mut()
                .expect("the session's policy rejoins its links' fragments in Routers");
            RouterLend::over(lend).lend_for(router, || {
                self.direct
                    .iter()
                    .filter(|&other| {
                        !core::ptr::eq(other, face)
                            && other
                                .try_slot()
                                .is_some_and(|other| other.0.rx().router_lent())
                    })
                    .count()
            })
        }))
    }
}

/// The Router of the face whose read slot `slot` is, which a face holds where its session's policy
/// rejoins its links' fragments in Routers (`reassembly-router` on), as a test of the Routers
/// opens its session.
#[cfg(all(test, feature = "std", feature = "reassembly-router"))]
fn router_of<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    slot: &mut RowRead<L, C, Abi>,
) -> &mut SessionReassembly {
    slot.rx_mut()
        .router
        .as_mut()
        .expect("the session's policy rejoins its links' fragments in Routers")
}

#[cfg(all(
    test,
    feature = "std",
    wz_leaders,
    any(feature = "listen", feature = "group")
))]
mod claim_room {
    use super::{Claim, Claims, LentSet};

    type Links = crate::tests::HostLinks;
    type Clock = wz_runtime_posix::host::Clock;
    type Abi = wz_capi_port::PortCallbacks;

    /// A read's claims are the rows it holds and its reach of the engine's room, so its frame
    /// holds no claim and a pass writes only the claims it makes. CONTROL: a claim is larger than
    /// a word. Turned red by claims held in the read's own value, a row for each face of the
    /// table, which a pass wrote whole and copied whole into its give-back (48 KB with the zenoh-c
    /// preset's thousand faces).
    #[test]
    fn a_reads_claims_hold_no_claim_in_its_frame() {
        let claim = core::mem::size_of::<Claim<'static, Links, Clock, Abi>>();
        let claims = core::mem::size_of::<Claims<'static, Links, Clock, Abi>>();
        let word = core::mem::size_of::<usize>();
        assert!(claim > word, "CONTROL: a claim takes {claim} B");
        assert!(
            claims <= core::mem::size_of::<LentSet>() + 2 * word,
            "a read's claims take {claims} B in its frame, a claim {claim} B"
        );
    }
}

#[cfg(all(test, feature = "threads", any(feature = "listen", feature = "group")))]
mod quiet_pass {
    use super::{QuietPass, ReadyRows};

    /// A quiet pass lends its turn the rows its wait found ready, written in the pump's set,
    /// rather than holding them: its value is smaller than the set and its two readings of the
    /// clock, so the hand-offs between the wait and the turn copy no word of the set. Turned red by
    /// a pass that carries the set by value.
    #[test]
    fn a_quiet_pass_lends_the_rows_its_wait_found_ready() {
        let set = core::mem::size_of::<ReadyRows>();
        let pass = core::mem::size_of::<QuietPass<'static>>();
        assert!(
            pass < set + 2 * core::mem::size_of::<u64>(),
            "a quiet pass takes {pass} B, the set of ready rows {set} B"
        );
    }
}

#[cfg(test)]
mod tag_laid_tests {
    /// An enum laid out by its tag, of a variant of no field and one of a field, as
    /// `super::RowRecords` is.
    #[derive(Debug, PartialEq)]
    #[repr(u8)]
    enum Laid {
        Empty = 0,
        Held([u64; 4]) = 1,
    }

    /// A variant's one field written at its place while the enum holds its variant of no field,
    /// and then the variant's tag, make the enum that variant with that field, and leave the
    /// variant of no field whole meanwhile (`RowRecords::link_place`, `RowRecords::hold_link`).
    /// Turned red by `field_place` answering a place other than the field's (`TagLaid`), or by
    /// `write_tag` writing anything but the tag.
    #[test]
    fn a_field_written_at_its_place_and_then_its_tag_is_the_variant() {
        let mut laid = Laid::Empty;
        // SAFETY: `Laid` is `repr(u8)` and `Held`'s one field is a `[u64; 4]`.
        unsafe { (*super::field_place(&mut laid, Laid::Held)).write([1, 2, 3, 4]) };
        assert_eq!(
            laid,
            Laid::Empty,
            "CONTROL: the field's bytes are the empty one's padding"
        );
        // SAFETY: `Held`'s tag is 1 and its field is whole.
        unsafe { super::write_tag(&mut laid, 1) };
        assert_eq!(laid, Laid::Held([1, 2, 3, 4]));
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
        type Links = <crate::tests::HostLinks as crate::ComposedLinks>::Closed;
        let bytes = core::mem::size_of::<
            super::DirectParts<Links, wz_runtime_posix::host::Clock, wz_capi_port::PortCallbacks>,
        >();
        std::println!("a link's parts, closed host links: {bytes} B");
        assert!(
            bytes <= DIRECT_PARTS_BOUND,
            "a link's parts take {bytes} B, over their bound of {DIRECT_PARTS_BOUND} B"
        );
    }

    /// A row's read column holds a link's pump or a group's handles in one place, so every face
    /// row is as large as the larger of them, not their sum. Turned red by a column that holds the
    /// group's handles beside the link's pump (`LinkRx` with a field of each).
    #[cfg(feature = "group")]
    #[test]
    fn a_rows_read_column_holds_a_link_or_a_group_in_one_place() {
        type Links = <crate::tests::HostLinks as crate::ComposedLinks>::Closed;
        type Clock = wz_runtime_posix::host::Clock;
        type Sink = super::super::SinkOf<Links>;
        type Group = super::super::GroupOf<Links>;
        let column =
            core::mem::size_of::<super::Column<Links, Clock, wz_capi_port::PortCallbacks>>();
        let link =
            core::mem::size_of::<super::DirectRecord<Links, Clock, wz_capi_port::PortCallbacks>>();
        let group = core::mem::size_of::<
            super::super::group::GroupPump<Sink, Clock, Group, wz_capi_port::PortCallbacks>,
        >();
        let rx = core::mem::size_of::<super::LinkRx<Links, Clock, wz_capi_port::PortCallbacks>>();
        std::println!(
            "a row's read column, closed host links: {column} B for a link's pump of {link} B \
             or a group's handles of {group} B; the row's receive {rx} B"
        );
        assert!(
            column < link + group,
            "the column ({column} B) holds one of the pump ({link} B) and the handles ({group} B)"
        );
    }
}

#[cfg(all(test, feature = "std", wz_dial_alone))]
mod hold_tests {
    /// A hold of the dial role's place alone that holds no wire says before any send that no send
    /// through it reaches a link, so a transfer's turn stops at its first place and a change walks
    /// no face where no pace is kept (`super::super::lends_no_link`); a hold with a wire says one is
    /// lent (`tests::replay`, the CONTROL of a change made while the link is lost). Turned red by
    /// an answer that does not read the held wire.
    #[test]
    fn a_hold_of_the_dial_place_that_holds_no_wire_lends_no_link() {
        type Sink = crate::engine::SinkOf<crate::tests::HostLinks>;
        let hold = super::FaceTx::<wz_runtime_posix::host::Clock, Sink> { wire: None };
        assert!(hold.lends_no_link(), "a place with no wire lends no link");
    }
}

/// Tell the peer of `opened`, a link taken off a port that the session has no room for, why it
/// goes before it goes (`link-refusal` `close-with-reason`): a Close of the link with the reason
/// upstream gives a link past the count it holds (`io/zenoh-transport/src/unicast/universal/transport.rs`
/// @ `return Err((e.into(), l, asl, close::reason::MAX_LINKS));`), which a peer's handshake reads
/// in place of its answer. What the peer sent first is read away before, so that the link ends
/// with the Close readable and not with the reset a socket closed over unread bytes answers with.
#[cfg(feature = "listen")]
fn refuse_with_reason<B: LinkBody<N>, N: wz_runtime_coop::link_cells::CountKind>(
    opened: &PlacedBody<B, N>,
) {
    use wz_runtime_coop::session_drive::{AfterUnit, OnUnit};
    use wz_session_core::link::BoxedLinkDriver as _;
    // SAFETY: the pump is read in this call alone, while `opened` holds the link.
    let pump = unsafe { opened.pump() };
    // A peer that dials writes its first message and waits: a few reads take what it sent.
    const READS: usize = 4;
    for _ in 0..READS {
        if !pump.lend(OnUnit::new(&mut |_: &[u8], _: bool| AfterUnit::Passed)) {
            break;
        }
    }
    let mut storage = [0u8; 4];
    let written = wz_session_core::tx_buf::over_slice(&mut storage, |out| {
        wz_session_core::handshake_encode::write_close(
            out,
            wz_session_core::close_reason::CloseReason::MaxLinks as u8,
            false,
        );
        Ok(())
    });
    let Some(close) = written.ok().and_then(|len| storage.get(..len)) else {
        return;
    };
    wz_session_core::diag_debug!(
        target: wz_session_core::diag::LINK_TARGET,
        "close sent at a port's refusal of a link it has no room for reason={}",
        wz_session_core::close_reason::CloseReason::MaxLinks as u8
    );
    let _ = opened.sink().tx_last(
        close,
        wz_session_core::reliability::Reliability::Reliable,
        true,
    );
    pump.service();
}

#[cfg(all(test, feature = "queryable", wz_face_spans))]
mod keep_final_tests {
    use super::keep_final;
    use core::cell::Cell;
    use wz_session_core::query_plane::UnsentFinal;

    type Abi = wz_capi_port::PortCallbacks;

    /// A Final whose query holds no row is left for the face's mark, which the read keeps it in
    /// once the session's lock is let go of (`DirectSink::keep_refused`), and the plane
    /// is told of no Final left in a row. Turned red by a Final no row holds sent at once under
    /// the session's lock, which leaves nothing for the place.
    #[test]
    fn a_final_no_row_holds_is_left_for_the_faces_send_place() {
        let plane = crate::engine::query::leaked_plane::<Abi>(1);
        let left = Cell::new(None);
        assert!(
            !keep_final(
                &plane,
                5,
                3,
                7,
                wz_session_core::sample::QosLevel::DEFAULT,
                &left,
            ),
            "no row is left owing"
        );
        let qos = wz_session_core::sample::QosLevel::DEFAULT;
        assert_eq!(left.get(), Some(UnsentFinal::of(5, 7, 3, qos)));
        assert!(
            !plane.with_holds(|holds| holds.has_unsent()),
            "no row holds the Final"
        );
    }

    /// A Final whose query holds its row stays there, owed to the query's place, and nothing is
    /// left for the face's send place. Turned red by a Final a row holds taken out of it as one
    /// no row holds.
    #[cfg(wz_owes_answers)]
    #[test]
    fn a_final_its_row_holds_stays_in_the_row() {
        let plane = crate::engine::query::leaked_plane::<Abi>(1);
        assert!(
            plane.with_holds(|holds| holds.arrive(5, 7, 3)),
            "CONTROL: the query takes the row"
        );
        let left = Cell::new(None);
        assert!(
            keep_final(
                &plane,
                5,
                3,
                7,
                wz_session_core::sample::QosLevel::DEFAULT,
                &left,
            ),
            "its face is to be marked as owed the row's Final"
        );
        assert_eq!(left.get(), None, "nothing is left for the place");
        let qos = wz_session_core::sample::QosLevel::DEFAULT;
        assert_eq!(
            plane.with_holds(|holds| holds.owed_at(3)),
            Some(UnsentFinal::of(5, 7, 3, qos)),
            "the Final is owed in its row"
        );
    }

    /// Where every send ends in its call, a Final whose query holds its row is left for the
    /// face's send place as one no row holds, and its row is let go of: the call that answered
    /// the query sends it once the session's lock is let go of. Turned red by a Final kept in its
    /// row there, which no walk of what the links are owed would send.
    #[cfg(not(wz_owes_answers))]
    #[test]
    fn a_final_its_row_holds_is_left_for_the_call_where_every_send_ends() {
        let plane = crate::engine::query::leaked_plane::<Abi>(1);
        assert!(
            plane.with_holds(|holds| holds.arrive(5, 7, 3)),
            "CONTROL: the query takes the row"
        );
        let left = Cell::new(None);
        assert!(
            !keep_final(
                &plane,
                5,
                3,
                7,
                wz_session_core::sample::QosLevel::DEFAULT,
                &left,
            ),
            "no face is marked as owed a row's Final"
        );
        let qos = wz_session_core::sample::QosLevel::DEFAULT;
        assert_eq!(left.get(), Some(UnsentFinal::of(5, 7, 3, qos)));
        assert!(
            plane.with_holds(|holds| holds.is_empty() && !holds.has_unsent()),
            "its row is let go of"
        );
    }
}

/// The wake a group's send part holds of its row (`RowWake`).
#[cfg(all(test, feature = "std", feature = "group"))]
mod row_wake_tests {
    use super::{ReadWord, RowWake};
    use core::ptr::NonNull;
    use wz_session_core::session_timers::{TimerEntry, NEVER};

    /// A wake that counts how many times it was rung.
    #[cfg(feature = "threads")]
    struct Rung(std::sync::atomic::AtomicUsize);

    #[cfg(feature = "threads")]
    impl std::task::Wake for Rung {
        fn wake(self: std::sync::Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &std::sync::Arc<Self>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// An arm of the row's wake makes the row's pump due at once and rings the session's wake
    /// once, and reaches nothing else: it holds the entry and the wake alone, so it ends a send
    /// under the row's send place and the session's lock with no lock of its own taken and nothing
    /// of the program's called. Turned red by an arm that leaves the entry where it stood, or
    /// rings no wake.
    #[test]
    fn a_rows_wake_makes_its_row_due_at_once_and_rings_the_readers_wake() {
        let entry = TimerEntry::<ReadWord>::never();
        #[cfg(feature = "threads")]
        let rung = std::sync::Arc::new(Rung(std::sync::atomic::AtomicUsize::new(0)));
        #[cfg(feature = "threads")]
        let reader = Some(core::task::Waker::from(std::sync::Arc::clone(&rung)));
        #[cfg(wz_tx_coalesce)]
        let waiting = crate::atomic::AtomicUsize::new(0);
        let wake = RowWake {
            entry: NonNull::from(&entry),
            #[cfg(feature = "threads")]
            reader: NonNull::from(&reader),
            #[cfg(wz_tx_coalesce)]
            waiting: NonNull::from(&waiting),
        };
        assert_eq!(
            entry.at_us(),
            NEVER,
            "CONTROL: nothing is due before the arm"
        );
        wake.arm();
        assert_eq!(entry.at_us(), 0, "the row's pump is due at once");
        #[cfg(feature = "threads")]
        assert_eq!(
            rung.0.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the reader's wake is rung once"
        );
    }

    /// A read is counted as waiting on the session's wake for as long as its wait lasts, which a
    /// row's wake reads to have a frame left open for it; a wait that ended, however it ended,
    /// is no longer counted. The CONTROL is the count before any wait. Turned red by a count the
    /// wait leaves behind (`WakeWait`'s drop), or a wake that reads another word
    /// (`RowWake::reader_waits`).
    #[cfg(wz_tx_coalesce)]
    #[test]
    fn a_rows_wake_reads_a_reader_waiting_only_while_it_waits() {
        let entry = TimerEntry::<ReadWord>::never();
        let reader = None;
        let waiting = crate::atomic::AtomicUsize::new(0);
        let wake = RowWake {
            entry: NonNull::from(&entry),
            reader: NonNull::from(&reader),
            waiting: NonNull::from(&waiting),
        };
        assert!(!wake.reader_waits(), "CONTROL: no read waits");
        {
            let _first = super::WakeWait::enter(&waiting);
            assert!(wake.reader_waits(), "a read waits");
            {
                let _second = super::WakeWait::enter(&waiting);
                assert!(wake.reader_waits());
            }
            assert!(wake.reader_waits(), "one read still waits");
        }
        assert!(!wake.reader_waits(), "every wait ended");
    }
}

// What a read its program steps came to, folded from its steps (`Session::read_took`), against the
// count of the units the steps took, which is what tells a read that took input from one that took
// none.
#[cfg(all(test, not(feature = "threads")))]
mod took_tests {
    use super::super::ReadTook;
    use super::Took;
    use alloc::vec::Vec;

    /// The read the count of its steps' units answers: input where the count moved, else no
    /// datagram where a link it stepped carries datagrams, else nothing.
    fn by_the_count(steps: &[(usize, bool)]) -> ReadTook {
        if steps.iter().map(|&(units, _)| units).sum::<usize>() != 0 {
            ReadTook::Input
        } else if steps.iter().any(|&(_, datagrams)| datagrams) {
            ReadTook::NoDatagram
        } else {
            ReadTook::Nothing
        }
    }

    /// Every read of up to three steps, each of a stream or a datagram link and taking 0, 1 or 3
    /// units, answers as the count of its units does: input exactly where a step took some, a
    /// read of none answering by the flows of its links. Turned red by a fold that keeps the last
    /// step's and not the most, or by a step of one unit read as none.
    #[test]
    fn a_reads_steps_answer_as_the_count_of_the_units_they_took() {
        let kinds: Vec<(usize, bool)> = [0, 1, 3]
            .into_iter()
            .flat_map(|units| [(units, false), (units, true)])
            .collect();
        let mut reads: Vec<Vec<(usize, bool)>> = alloc::vec![Vec::new()];
        for _ in 0..3 {
            let longer: Vec<Vec<(usize, bool)>> = reads
                .iter()
                .filter(|read| read.len() == reads.last().map_or(0, Vec::len))
                .flat_map(|read| {
                    kinds.iter().map(move |&step| {
                        let mut read = read.clone();
                        read.push(step);
                        read
                    })
                })
                .collect();
            reads.extend(longer);
        }
        assert_eq!(
            reads.len(),
            1 + 6 + 36 + 216,
            "every read of up to three steps"
        );
        for steps in &reads {
            let mut took = Took::NONE;
            for &(units, datagrams) in steps {
                took.and(Took::of_step(units, || datagrams));
            }
            assert_eq!(took.read(), by_the_count(steps), "steps {steps:?}");
        }
    }

    /// A step that took input is not asked its link's flow, which only a read that took nothing
    /// answers by.
    #[test]
    fn a_step_that_took_input_reads_no_flow() {
        assert_eq!(
            Took::of_step(1, || unreachable!("the flow of a step that took input")).read(),
            ReadTook::Input
        );
        assert_eq!(Took::of_step(0, || true).read(), ReadTook::NoDatagram);
        assert_eq!(Took::of_step(0, || false).read(), ReadTook::Nothing);
        assert_eq!(Took::NONE.read(), ReadTook::Nothing, "a read of no step");
    }
}

#[cfg(all(test, wz_face_writes))]
mod set_places_walk {
    use super::SetPlaces;

    /// The places a walk of `words` and of every place below `every_to` names, in order, and
    /// how many: at most eight are kept.
    fn walked(words: &[u64], every_to: usize) -> ([usize; 8], usize) {
        let mut at = [usize::MAX; 8];
        let mut n = 0;
        for place in SetPlaces::over(words, every_to) {
            if let Some(slot) = at.get_mut(n) {
                *slot = place;
            }
            n += 1;
        }
        (at, n)
    }

    /// A set of one word names its places by its bits and nothing past them. Turned red by a
    /// walk that drops the first word's bits, that takes a word past the set, or that reads a
    /// place of a set of every face into a set named by its bits.
    #[test]
    fn a_set_of_one_word_walks_its_bits_alone() {
        assert_eq!(
            walked(&[0b100], 0),
            (
                [
                    2,
                    usize::MAX,
                    usize::MAX,
                    usize::MAX,
                    usize::MAX,
                    usize::MAX,
                    usize::MAX,
                    usize::MAX
                ],
                1
            )
        );
        let (at, n) = walked(&[(1 << 0) | (1 << 63)], 0);
        assert_eq!((n, at[0], at[1]), (2, 0, 63));
        assert_eq!(walked(&[0], 0).1, 0, "an empty word names no place");
        assert_eq!(walked(&[], 0).1, 0, "a set of no word names no place");
    }

    /// The places of a word past the first stand past its width. Turned red by a base that does
    /// not step a word's width from one word to the next.
    #[test]
    fn a_set_of_two_words_walks_the_second_past_the_first() {
        let (at, n) = walked(&[1 << 5, 1 << 1], 0);
        assert_eq!((n, at[0], at[1]), (2, 5, 65));
        let (at, n) = walked(&[0, 1], 0);
        assert_eq!((n, at[0]), (1, 64));
    }

    /// A set of every face names every place below its end, past a word's width too. Turned red
    /// by a mask that names a place at or past the end, or one that stops at the first word.
    #[test]
    fn a_set_of_every_face_walks_every_place_below_its_end() {
        let (at, n) = walked(&[], 3);
        assert_eq!((n, at[0], at[1], at[2]), (3, 0, 1, 2));
        assert_eq!(walked(&[], 70).1, 70);
        assert_eq!(walked(&[], 64).1, 64);
        assert_eq!(walked(&[], 0).1, 0, "a table with no row made names none");
    }
}
