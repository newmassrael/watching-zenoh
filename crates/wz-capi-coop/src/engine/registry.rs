// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's application layer holds, and what it reads of each face, in the two parts a
//! session that listens needs apart (`docs/capi-pico-on-coop-engine.md`, section 7).
//!
//! - the application's half ([`AppHold`]), what the application registered (its subscribers,
//!   queryables, local tokens, the listeners on what a peer declares), once for the session however
//!   many peers it comes to hold, a field of the session's state of its own;
//! - one row of the session core for each face ([`FaceRow`]): the face's number and the life of
//!   its link, and its set, what ONE peer wrote (its key aliases, its subscribers, queryables and
//!   tokens, its interests, the replies and Finals its queries are owed), which is scoped by that
//!   peer's transport session and so cannot be shared, and how the face reads its peer's
//!   Responses. The session's gets asked of the face are bits of each get's row, at the face's
//!   place ([`GetColumn`]), not a table of the face's. A face's row is a column of its
//!   record in the face table ([`RowHold`]): its set built where the record lies as the face is
//!   made (`Sets::make_set`), never moved, and gone with the record. The registry keeps no
//!   table of the rows and no mark of which face holds which place: every dispatch of a face is
//!   handed the face table ([`FaceSets`]), which finds the face's row by its place and names the
//!   faces beside it.
//!
//! What a peer writes by its own choice (its aliases, its declarations and the repeats of them,
//! its interests) is not lent to each set at the bound of one peer: each kind of row lies in one
//! pool of the session's (`lend_peer_pools`), and a face's tables are lists of the rows its peer holds
//! there. A face keeps the bound of one peer; the pool bounds what the faces hold together, and a
//! face that goes gives back its rows, and only its.
//!
//! The dial role's face is made with the face table and never removed: a link lost and dialled
//! again is the same face, whose tables were emptied when it was lost. An accepted face is added
//! when its link is, and removed with it. The dispatch order and the rules are those of the
//! observer this replaces (`ApplicationLayerObserver`), which the heap tests of `slot_observer`
//! hold.
//!
//! What builds each face's set ([`Sets`]), what the faces' departures count ([`Departed`]), the
//! read of the session's own queryables' replies, its delivery and its declaration watches are parts
//! of the session's state, each written at its place by the open (`lend_session`), and this module
//! keeps no value of its own beside them. A dispatch of a face is handed the session's state and
//! the face table together, each borrowed for it ([`Dispatch`]).
//!
//! A matching listener on a publisher matches while ANY face's peer holds a subscriber for it,
//! so the verdicts that one face's dispatch reaches count the other faces' declarations beside
//! its own (`Others`, `slot_observer::OtherPeers`).

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use super::decl_watch::WatchObserver;
#[cfg(any(
    feature = "push",
    feature = "queryable",
    feature = "query",
    feature = "liveliness"
))]
use wz_session_core::bounded::KeyMaker;
use wz_session_core::bounded::ZeroEmpty;
#[cfg(all(test, wz_face_spans))]
use wz_session_core::bounded::{Arena, LendRefused};
#[cfg(wz_face_spans)]
use wz_session_core::bounded::{At, Laid};

use crate::RowPolicy;
use wz_capi_port::EngineCallbacks;
#[cfg(feature = "liveliness")]
use wz_session_core::declare::liveliness_subscriber::KnownToken;
use wz_session_core::driver_loop::IterationEvent;
use wz_session_core::face_table::Strided;
use wz_session_core::key_arena::KeySpace;
#[cfg(any(
    feature = "push",
    feature = "queryable",
    feature = "query",
    feature = "liveliness"
))]
use wz_session_core::key_arena::LentKeys;
#[cfg(feature = "liveliness")]
use wz_session_core::keyexpr_match::AskedKey;
use wz_session_core::limits::SessionLimits;
#[cfg(wz_face_spans)]
use wz_session_core::peer_row::PeerRow;
use wz_session_core::peer_row::{PeerLocked, PeerParts};
#[cfg(all(test, wz_face_spans))]
use wz_session_core::peer_tables::lend_peer_pools;
#[cfg(feature = "push")]
use wz_session_core::pubsub::LentPush;
#[cfg(feature = "queryable")]
use wz_session_core::reply_stage::RequestFinals;
#[cfg(feature = "liveliness-get")]
use wz_session_core::response_sink::LivelinessGetPrune;
#[cfg(feature = "interest-answer")]
use wz_session_core::response_sink::{DeclareReplySink, ResponseSink};
#[cfg(not(wz_counts_others))]
use wz_session_core::slot_observer::NoOtherPeers;
#[cfg(not(feature = "liveliness-get"))]
use wz_session_core::slot_observer::NoRequesters;
#[cfg(not(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
)))]
use wz_session_core::slot_observer::NoSink;
#[cfg(wz_counts_others)]
use wz_session_core::slot_observer::OtherPeers;
#[cfg(feature = "declare")]
use wz_session_core::slot_observer::TakenAhead;
use wz_session_core::slot_observer::{ObserverSinks, SlotObserverOf};

#[cfg(feature = "query")]
use super::GetCall;
use super::{DispatchDelivery, SubscriberRow};
#[cfg(all(test, wz_face_spans))]
use crate::arena::FacePeers;
use wz_session_core::session_state::{MatchingRead, SessionState};
#[cfg(feature = "query")]
use wz_session_core::session_tables::{GetKind, PendingGetHandle};
#[cfg(any(
    wz_group_senders,
    all(feature = "group", feature = "liveliness-get"),
    all(feature = "liveliness", wz_counts_others),
    feature = "group"
))]
use wz_session_core::session_zid::SessionZid;

use wz_session_core::declare::matching::MatchingSink;
#[cfg(feature = "group")]
use wz_session_core::declare::remote::DeclKind;
use wz_session_core::declare::remote::KeyRule;
use wz_session_core::link_life::{LinkRole, LinkTimes};
use wz_session_core::policy::AggregateFilterMatch;
use wz_session_core::policy_binding::{Bound, PolicyValue};
use wz_session_core::session_tables::told::{FaceMarks, ToldAll};
use wz_session_core::session_tables::{PeerDeclarations, Plane};

#[allow(unused_imports)]
use crate::prelude::*;
use core::mem::ManuallyDrop;
use core::mem::MaybeUninit;
use core::ptr::NonNull;

/// A face of the session, named for as long as the session holds it.
pub(super) type FaceId = u64;

/// The dial role's face: accepted faces take the ids beneath it.
pub(super) const DIAL_FACE: FaceId = 1 << 62;

/// The places of the face table a get may hold a leg on at once: every place the face table has.
#[cfg(feature = "query")]
pub(super) const LEG_PLACES: usize = FACE_SETS;

/// The places of a get's column: each place of the face table and, where the session answers its
/// own gets, the session itself ([`LOCAL_PLACE`]), in the router role, the router, and, in a build
/// that joins groups or whose request waits for its links' room, the get's own issue
/// ([`ISSUE_PLACE`]).
#[cfg(feature = "query")]
pub(super) const LEG_FACES: usize = LEG_PLACES
    + cfg!(any(feature = "local-queryable", wz_own_snapshot)) as usize
    + cfg!(feature = "router") as usize
    + cfg!(any(feature = "group", wz_issue_waits)) as usize;

/// The place of a get's leg on the router the engine owns (`router`): one past the session's own,
/// which no face takes, so the leg outlives every link, as the router's own query does.
#[cfg(all(feature = "query", feature = "router"))]
pub(super) const ROUTER_PLACE: usize =
    LEG_PLACES + cfg!(any(feature = "local-queryable", wz_own_snapshot)) as usize;

/// The place of the leg a get's issue owes it until its last hold: from the hold that begins it
/// where groups are asked, past the links and their members counted as they are, so that no answer
/// of a link leaves the get owing nothing before; and from the first wait for a link's room of a
/// request whose call answers for its link's end, so that a link lost in that wait ends the call
/// alone. The last place of the column, which no face takes, so no loss ends the leg.
#[cfg(all(feature = "query", any(feature = "group", wz_issue_waits)))]
pub(super) const ISSUE_PLACE: usize = LEG_FACES - 1;

/// The place of a get's leg on the session itself in the get's column, a query's on its own
/// queryables and a snapshot's on its own tokens: one past every place of the face table, which no
/// face takes, so the leg outlives every link.
#[cfg(any(feature = "local-queryable", wz_own_snapshot))]
pub(super) const LOCAL_PLACE: usize = LEG_PLACES;

/// The column of a pending get's row keeping what its legs still owe (`CoopRows::GetLegs`): the
/// faces that owe it a Final, a bit for each of the column's places, and the member Finals of each
/// group the get is asked of, as many groups as the session joins at most
/// (`crate::arena::GROUP_FACES`), so a face's loss ends its own legs and a reply is taken only of a
/// face that owes one. A get's legs are its row's alone, so a get's end, its cancel and its sweep
/// forget nothing anywhere else.
///
/// Owing a leg is not a write of the face's peer tables (`MatchingRead::written`): a leg is the
/// session's own ask, which no answer read off the peers' declarations depends on, so it owes
/// neither the session's bookkeeping, nor a read of the matching listeners, nor a move of what a
/// plan stands on; its deadline owes the bookkeeping by time instead (`Ledger::owe_leg_due`).
#[cfg(feature = "query")]
pub(super) type GetColumn = wz_session_core::get_legs::OwedLegs<
    { LEG_FACES.div_ceil(u64::BITS as usize) },
    { GROUP_WORDS },
>;
/// The words a get's column has for its groups: a debt for each group the session joins at most, and,
/// where that is one, a second for which of its members owe it, in room the column's alignment left.
#[cfg(feature = "query")]
const GROUP_WORDS: usize = if crate::arena::GROUP_FACES == 1 {
    2
} else {
    crate::arena::GROUP_FACES
};
/// A set of the places of [`GetColumn`]: of the links a get's issue asks, takes back or waits for.
#[cfg(feature = "query")]
pub(super) type LinkLegs =
    wz_session_core::get_legs::LegPlaces<{ LEG_FACES.div_ceil(u64::BITS as usize) }>;
/// What one issue of a get noted of each face it sent the request to, as wide as [`LinkLegs`].
#[cfg(feature = "query")]
pub(super) type LinkNotes =
    wz_session_core::get_legs::LegNotes<{ LEG_FACES.div_ceil(u64::BITS as usize) }>;
/// See the form of a build that asks gets: a build that asks none keeps no column.
#[cfg(not(feature = "query"))]
pub(super) type GetColumn = wz_session_core::get_legs::OwedLegs<0, 0>;

/// Whether ending a leg of the get `get` names left it, as `left` says, to others, where it is a
/// subscriber's column's: that hands on what the one answered for (`EngineHalf::face_answered`). Never
/// in a build that holds none.
#[cfg(feature = "query")]
fn leaves_columns<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    get: PendingGetHandle,
    left: Option<wz_session_core::session_tables::LegEnded>,
) -> bool {
    use wz_session_core::session_tables::LegEnded;
    cfg!(feature = "advanced") && left == Some(LegEnded::Owed) && tables.is_columns_query(get)
}

/// The get whose leg on the session's own queryables a reply or a Final of theirs carrying `rid`
/// answers: the row the id names, while its column holds [`LOCAL_PLACE`]. `None` for an id that
/// names no live get, or one the session's own queryables owe nothing.
#[cfg(feature = "local-queryable")]
pub(super) fn own_get_of<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    rid: wz_session_core::wire_id::RequestId,
) -> Option<PendingGetHandle> {
    use wz_session_core::get_legs::LegColumn;
    let (get, row) = tables.pending_get(rid)?;
    row.owed().owes(LOCAL_PLACE).then_some(get)
}

/// The get whose leg on the router a reply or a Final the router routed to the session, carrying
/// `rid`, answers: the row the id names, while its column holds [`ROUTER_PLACE`]. `None` for an id
/// that names no live get, or one the router owes nothing.
#[cfg(all(feature = "query", feature = "router"))]
fn routed_get_of<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    rid: wz_session_core::wire_id::RequestId,
) -> Option<PendingGetHandle> {
    use wz_session_core::get_legs::LegColumn;
    let (get, row) = tables.pending_get(rid)?;
    row.owed().owes(ROUTER_PLACE).then_some(get)
}

/// The pending snapshot the Interest id `interest_id` names, while the face at place `at` owes it
/// a Final: what a token or a DeclFinal of that face answers. `None` for an id that names no
/// pending snapshot, or one that face was not asked.
#[cfg(feature = "liveliness-get")]
fn snapshot_asked_of<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    interest_id: wz_session_core::wire_id::InterestId,
    at: usize,
) -> Option<PendingGetHandle> {
    use wz_session_core::get_legs::LegColumn;
    let get = tables.snapshot_get(interest_id)?;
    let row = tables.kept_pending_get(get)?;
    row.owed().owes(at).then_some(get)
}

/// The get a message of the face at place `at` answers by `answered`, whose request id is the get's own,
/// with what the get is. `None` for an id that names none, and for an Interest of no snapshot that face
/// was asked (`snapshot_asked_of`).
// Out of line: the parts of an answer that are lost or on their way read it as the answer itself does.
#[cfg(feature = "query")]
#[inline(never)]
pub(super) fn get_answered<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    answered: wz_session_core::network_message::Answered,
    at: usize,
) -> Option<(PendingGetHandle, wz_session_core::session_tables::GetKind)> {
    use wz_session_core::network_message::Answered;
    use wz_session_core::session_tables::GetKind;
    match answered {
        Answered::Request(rid) => {
            let get = wz_session_core::session_tables::get_of_request(rid)?;
            Some((get, GetKind::Query))
        }
        #[cfg(feature = "liveliness-get")]
        Answered::Interest(id) => Some((snapshot_asked_of(tables, id, at)?, GetKind::Snapshot)),
        #[cfg(not(feature = "liveliness-get"))]
        Answered::Interest(_) => {
            let _ = (tables, at);
            None
        }
    }
}

/// What builds each face's set where its record lies as the face is made, and how many places the
/// session's faces take: from the span the open reserved for the face's place, its peer's rows in
/// the session's pools, where the open lends the tables, or counted where they take their memory on
/// use, or over the rows a region keeps for the place. The session's table of faces
/// holds it as its maker ([`FaceTable`]'s `maker`), which each taker of a place is handed to make
/// the face's row there.
pub(super) struct Sets {
    source: sets::SetSource,
}

impl Sets {
    /// The sets' part of a region whose faces come and go: each place of the face table, of
    /// `header` bytes, reserved from `arena` after the head as one run, each set's keys in `keys`.
    /// Refused when the arena has not the run. The tests' form; an open lends
    /// the places as its plan laid them out ([`Self::laid`]).
    #[cfg(all(test, wz_face_spans))]
    pub(super) fn reserved(
        arena: &mut Arena,
        keys: KeySpace,
        peers: &FacePeers,
        header: usize,
    ) -> Result<Self, LendRefused> {
        sets::SetSource::reserved(arena, keys, peers, header).map(Self::of)
    }

    /// The sets' part of a region whose faces come and go over the places its plan laid out at `at`
    /// of `laid`, which the open judged hold a place of `header` bytes for each of the plan's
    /// `count` sets ([`sets::SetSource::laid`]): nothing is refused.
    #[cfg(wz_face_spans)]
    pub(super) fn laid(laid: &Laid, at: At, keys: KeySpace, count: usize, header: usize) -> Self {
        Self::of(sets::SetSource::laid(laid, at, keys, count, header))
    }

    /// Where the places lie, the first, the bytes from one place's block to the next and how many:
    /// what the faces' read slots lie in beside the places (`direct::FaceSlots`).
    #[cfg(wz_face_spans)]
    pub(super) fn places_at(&self) -> (NonNull<u8>, usize, usize) {
        self.source.places_at()
    }

    /// The places of the session's table of faces in the rows of the blocks these sets reserved:
    /// each the locked part of its block's row (`direct::FaceSlots`).
    #[cfg(wz_face_spans)]
    pub(super) fn row_places<Rec: PeerParts>(&self) -> FacePlaceStore<Rec> {
        const {
            assert!(
                core::mem::align_of::<PeerRow<Rec>>() <= wz_session_core::bounded::ARENA_ALIGN,
                "a block's row is aligned for a row"
            )
        };
        let (blocks, stride, count) = self.source.places_at();
        debug_assert!(
            stride >= core::mem::size_of::<PeerRow<Rec>>() || count == 0,
            "a row's bytes come before the next row"
        );
        // SAFETY: the blocks were lent at the open, `count` of them `stride` bytes apart, each on
        // the arena's alignment and of at least a row's bytes, each holding its face's row; the
        // arena outlives the table, and only the table reaches a row's locked part.
        unsafe { PeerRow::locked_places(blocks.cast(), stride, count) }
    }

    /// Write at `at` the session's table of its faces over the places of `store`, the locked parts
    /// of the faces' rows, none held, these sets building each face's set as the face takes a
    /// place: written where it lies, never in a frame.
    ///
    /// # Safety
    /// `at` is aligned and valid for writes of a table, which nothing else reaches during the call;
    /// what it held is overwritten without a drop.
    pub(super) unsafe fn write_face_table<Rec: PeerParts + FaceGroups>(
        self,
        at: NonNull<FaceTable<Rec>>,
        store: FacePlaceStore<Rec>,
    ) {
        // SAFETY: the caller's contract.
        unsafe { FaceTable::write_ranged_in(at, store, Rec::no_groups(), self) };
    }

    /// The sets of a session's region, whose faces' places the region keeps: each set's keys in
    /// `keys`, the region's key arena's space.
    #[cfg(not(wz_face_spans))]
    pub(in crate::engine) fn region(keys: KeySpace) -> Self {
        Self::of(sets::SetSource::region(keys))
    }

    /// The sets' part that builds each face's set from `source`.
    pub(super) fn of(source: sets::SetSource) -> Self {
        Self { source }
    }

    /// Build in `place`, which is overwritten without dropping what it held, the set columns of
    /// a face's row: its tables held to the session's `limits`, read where the session holds them,
    /// their keys in the session's keys, what its peer writes in the session's pools or counted
    /// (`sets::SetSource::build`). The face's record holds the row where it lies from then on, and
    /// writes the face's number and life into it ([`FaceRow::write_face`]).
    pub(super) fn make_set(&mut self, place: &mut MaybeUninit<RowHold>, limits: &SessionLimits) {
        self.source.build(place, limits);
    }

    /// How many places the session's faces take: the places of every table of the session's faces,
    /// as the table made by these sets has them (`FaceTable::places`). Read by the tests that build
    /// a face table of their own (`test_faces`).
    #[cfg(all(test, wz_face_spans))]
    pub(super) fn face_places(&self) -> usize {
        self.source.places()
    }
}

/// What the session keeps of the faces' departures apart from their places: the count of the
/// changes of what the lost links' tokens owe that move no other count. What a face that went
/// still owes the liveliness subscribers is its set's, which its place keeps until every token is
/// retracted. The session's state holds it as its departed part (`SessionParts::Departed`).
#[derive(Default)]
pub(super) struct Departed {
    /// The changes of what the lost links' tokens still owe the liveliness subscribers
    /// (`FaceSets::retracting`) that move no other count: a link's loss and each retraction
    /// taken. What the session's due is read off (`Timing::due_inputs`).
    #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
    retractions_moved: u32,
}

// No change counted.
wz_session_core::zero_empty!(Departed {
    #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
    retractions_moved,
});

impl Departed {
    /// The count of the changes of what the lost links' tokens owe that move no other count.
    #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
    pub(super) fn retractions_moved(&self) -> u32 {
        self.retractions_moved
    }

    /// A lost link's tokens owe one retraction fewer or more: what the session's due reads.
    #[cfg(feature = "liveliness")]
    fn retractions_changed(&mut self) {
        #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
        {
            self.retractions_moved = self.retractions_moved.wrapping_add(1);
        }
    }

    /// The link of face `id` was lost: every token its peer declared is gone, and the liveliness
    /// subscribers are to be told each is. The face's set owes them the retractions until
    /// `Dispatch::retract_owed` or `Departed::take_lost_token` has handed every one, its place
    /// kept for them if the face goes first.
    #[cfg(feature = "liveliness")]
    pub(super) fn lose_tokens(&mut self, faces: &mut impl FaceSets, id: FaceId) {
        self.retractions_changed();
        let held = faces.held(id);
        if let Some(face) = faces.set_mut(held) {
            face.retracting = true;
        }
    }

    /// The next token a face whose link was lost owes the liveliness subscribers, its row unbound
    /// and its `Delete` written into `news`, for a read that hands it to them one row at a time
    /// with the session let go of: the place of the face it came over, none once no face owes
    /// one. They go in the order of the sets `faces` walks
    /// (`FaceSets::each_retracting`), each face's in ascending id. A face left owing none retracts
    /// no more.
    #[cfg(feature = "liveliness")]
    pub(super) fn take_lost_token(
        &mut self,
        matching: &MatchingRead,
        faces: &mut impl FaceSets,
        news: &mut wz_session_core::declare::liveliness_subscriber::TokenNews,
    ) -> Option<usize> {
        self.retractions_changed();
        let mut taken = None;
        faces.each_retracting(OnRetracting::new(&mut |at, set| {
            if set.peer.tokens_mut().take_lost(&mut *news) {
                taken = Some(at);
                false
            } else {
                set.retracting = false;
                true
            }
        }));
        if taken.is_some() {
            matching.wrote();
        }
        taken
    }
}

#[cfg(all(
    test,
    feature = "liveliness",
    any(feature = "listen", feature = "group")
))]
mod departed_tests {
    use super::Departed;

    /// The departed part an open leaves as its zeroed image holds it counts no change. Turned red
    /// by a part whose empty value is not all zero bytes.
    #[test]
    fn a_zeroed_departed_part_counts_no_change() {
        // SAFETY: the part is `ZeroEmpty`: all zero bytes are a valid value of it.
        let zeroed: Departed = unsafe { core::mem::zeroed() };
        assert_eq!(zeroed.retractions_moved(), 0);
    }
}

/// What an answer a link's read has not read yet holds of its get (`DirectSink::leaves_behind`).
#[cfg(wz_leaves_answers)]
pub(super) type Reserved<Abi> = wz_session_core::session_tables::Reserved<
    wz_session_core::row_callback::RowCall<super::CoopGet<Abi>>,
>;

/// Admit `reply`, come from the face at place `at` (and `from` the member of the group there, where
/// the engine names the member a group's reply came from, and the tag of its records, 0 for a link's
/// peer), to the get `get` names, of the kind
/// `answers`, under the tables' key gate where that is a query, the get's standing, that face's
/// leg, its gate and its consolidation (`SessionTables::admit_reply`, the one admission): the call
/// begun on its row for a reply let through, to make once the session is let go of; none for one
/// held back or dropped, which of the two its answer says.
/// Out of line: a peer's Response, the session's own reply and a snapshot's token are admitted by
/// this one body, the kind passed as data, not folded into a copy for each.
#[cfg(feature = "query")]
#[inline(never)]
fn admit_to<Abi: EngineCallbacks>(
    tables: &mut super::CoopTables<Abi>,
    get: PendingGetHandle,
    answers: GetKind,
    at: usize,
    from: (Option<&[u8]>, u64),
    reply: &wz_session_core::reply_sink::ReplyRef<'_>,
    #[cfg(wz_leaves_answers)] taken: &mut Option<Reserved<Abi>>,
) -> wz_session_core::session_tables::ReplyAdmitted<GetCall<Abi>> {
    use wz_session_core::session_tables::ReplyAdmitted;
    #[cfg(wz_leaves_answers)]
    let admitted = tables.admit_reply_placed(get, answers, at, from, reply, taken);
    #[cfg(all(any(wz_group_senders, feature = "advanced"), not(wz_leaves_answers)))]
    let admitted = tables.admit_reply_from(get, answers, at, from, reply);
    #[cfg(not(any(wz_group_senders, feature = "advanced", wz_leaves_answers)))]
    let admitted = {
        let _ = from;
        tables.admit_reply(get, answers, at, reply)
    };
    match admitted {
        ReplyAdmitted::Passed(call) => ReplyAdmitted::Passed(call.map(GetCall::<Abi>::new)),
        ReplyAdmitted::Held => ReplyAdmitted::Held,
        ReplyAdmitted::Dropped => ReplyAdmitted::Dropped,
        ReplyAdmitted::Refused => ReplyAdmitted::Refused,
        ReplyAdmitted::Lost => ReplyAdmitted::Lost,
    }
}

/// The stack `reply` is admitted to its get with, read off the get's row in `tables`
/// (`Dispatch::arrived_stack`): one body for a peer's reply and a routed one.
#[cfg(all(feature = "query", feature = "pubsub-ts-stack"))]
fn arrived_stack_in<Abi: EngineCallbacks>(
    tables: &super::CoopTables<Abi>,
    reply: &wz_session_core::reply_sink::ReplyRef<'_>,
) -> Option<wz_session_core::ts_stack::TsStack> {
    // A reply that carries no stack names no row to look at.
    reply.ts_stack?;
    let (_, row) = tables.pending_get(reply.rid)?;
    row.arrival()?.arrived(reply)
}

/// The face a peer's Response came by, looked up once for the reply's whole hand
/// (`Dispatch::reply_face`): its set, which the reply is read over, and the session's tables, whose
/// key gate admits it and which hold the get's row it is admitted to. Every step of the hand reads
/// the face through it, so none looks the face up again by its handle.
#[cfg(feature = "query")]
pub(super) struct ReplyFace<'d, Abi: EngineCallbacks> {
    at: usize,
    set: &'d mut FaceRow,
    tables: &'d mut super::CoopTables<Abi>,
}

#[cfg(feature = "query")]
impl<Abi: EngineCallbacks> ReplyFace<'_, Abi> {
    /// The reply of the Response `record` lends, read over the frame, the face's peer and `room`
    /// as the face's dispatch reads it (`wz_session_core::reply::lend_response`), for a read that
    /// hands it to the get it answers with the session let go of (`replies`). A record that is no
    /// Response lends nothing.
    pub(super) fn lend<'s, 'a: 's, 'f>(
        &'s self,
        record: &wz_session_core::driver_loop::InPlaceRecord<'a, 'f>,
        room: &'s mut wz_session_core::reply::ReplyRoom,
    ) -> wz_session_core::reply::LentResponse<'s> {
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&*self.tables);
        let spaces = self
            .set
            .peer
            .subscribers()
            .mapping_spaces_over(own)
            .from_sender(record.sender());
        // A build that answers queries takes each reply as what it says (`DirectSink::takes_asks`).
        wz_session_core::reply::lend_response(record, spaces, room, cfg!(feature = "queryable"))
    }

    /// The owned projection of the Response `record` lends, which the lent form does not
    /// represent (`OwedToProjection`): the reply its owned form delivers.
    pub(super) fn project(
        &mut self,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
    ) -> Option<wz_session_core::reply::InboundReply> {
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&*self.tables);
        let spaces = self
            .set
            .peer
            .subscribers()
            .mapping_spaces_over(own)
            .from_sender(record.sender());
        self.set.replies.project_record(record, spaces)
    }

    /// The stack `reply` is admitted to its get with (`Dispatch::arrived_stack`).
    #[cfg(feature = "pubsub-ts-stack")]
    pub(super) fn arrived_stack(
        &self,
        reply: &wz_session_core::reply_sink::ReplyRef<'_>,
    ) -> Option<wz_session_core::ts_stack::TsStack> {
        arrived_stack_in(&*self.tables, reply)
    }

    /// Admit `reply`, lent (`Self::lend`) or projected (`Self::project`), to the get its id
    /// names (the tables' key gate, then the get's row the id carries, compared whole by the
    /// admission), under the get's standing, the face's leg, its gate and its consolidation
    /// (`SessionTables::admit_reply`): the call begun on the get's row for a reply let through, to
    /// make once the session is let go of. A reply held back, dropped, lost, or of a face the get's
    /// row holds no leg of begins none, which its answer says.
    pub(super) fn admit(
        &mut self,
        #[cfg(wz_group_senders)] sender: Option<wz_session_core::session_zid::SessionZid>,
        tag: u64,
        reply: &wz_session_core::reply_sink::ReplyRef<'_>,
        #[cfg(wz_leaves_answers)] taken: &mut Option<Reserved<Abi>>,
    ) -> wz_session_core::session_tables::ReplyAdmitted<GetCall<Abi>> {
        // Every leg to a peer carries its get's one id: the handle is read off it, and the
        // tables' key gate, the row and the face's leg are read by the one admission.
        let Some(get) = wz_session_core::session_tables::get_of_request(reply.rid) else {
            return wz_session_core::session_tables::ReplyAdmitted::Dropped;
        };
        // A group's reply is admitted as from the member that sent it; a link's names none.
        #[cfg(wz_group_senders)]
        let member = sender.as_ref().map(SessionZid::as_slice);
        #[cfg(not(wz_group_senders))]
        let member = None;
        admit_to(
            self.tables,
            get,
            GetKind::Query,
            self.at,
            (member, tag),
            reply,
            #[cfg(wz_leaves_answers)]
            taken,
        )
    }
}

/// The session's snapshots as the observer's fan of one face reads them: the engine hands every
/// reply, token and Final its faces read to the gets' rows itself (`Dispatch::dispatch_record`),
/// so the fan hands them none; it only keeps a token that answers a snapshot from the liveliness
/// subscribers. Which token that is the Declare's own entry found, in the one look at the pending
/// snapshots it makes (`lend_token`), and tells the fan here: the fan reads no table of gets.
#[cfg(feature = "liveliness-get")]
#[derive(Default)]
pub(super) struct SnapshotAsks {
    /// The Interest id of a pending snapshot asked of the face that the Declare answers.
    claimed: Option<u64>,
}

#[cfg(feature = "liveliness-get")]
impl wz_session_core::slot_observer::RequesterTables for SnapshotAsks {
    fn claims(&self, interest_id: u64) -> bool {
        self.claimed == Some(interest_id)
    }

    // A snapshot's end stages no prune: the engine declares again from its own entries, and keeps
    // no cache of the Interests it asked.
    fn has_finalized(&self) -> bool {
        false
    }

    fn drain_prunes<S: LivelinessGetPrune>(&mut self, _sink: &S) {}
}

/// What the observer's fan of one face reads of the session's gets: the snapshots pending on it,
/// in a build that asks them; none otherwise, the engine handing every reply and Final to the legs
/// itself, so the fan and the drains keep no path for gets.
#[cfg(feature = "liveliness-get")]
type FaceAsks = SnapshotAsks;
#[cfg(not(feature = "liveliness-get"))]
type FaceAsks = NoRequesters;

/// What [`ControlParts::dispatch_declare_record`] read a peer's Declare as, under the session's
/// lock, for the read that hands it out with the lock let go of.
#[cfg(feature = "liveliness")]
pub(super) enum TokenLent {
    /// No token to hand: a declaration of another kind, or a face the session no longer holds.
    Nothing,
    /// An alive token answering the pending liveliness get `get`, which the interest id
    /// `interest_id` it was declared under names, its key written into the key of the news the
    /// caller lent.
    #[cfg(feature = "liveliness-get")]
    Token {
        interest_id: wz_session_core::wire_id::InterestId,
        get: PendingGetHandle,
    },
    /// A peer token bound or unbound in the face's peer table, what the liveliness subscribers
    /// are told of it written into the news the caller lent.
    News {
        /// The face's rows refused the token, so the columns of the liveliness subscribers alone
        /// are told of it.
        #[cfg(feature = "advanced")]
        missed: bool,
    },
}

/// Where the Declare's own entry lends a peer's token (`ControlParts::dispatch_declare_record`),
/// on the reader's stack, for the read that hands it out with the session's lock let go of.
#[cfg(feature = "liveliness")]
pub(super) struct TokenRoom {
    /// What the token was read as.
    pub(super) lent: TokenLent,
    /// What the liveliness subscribers are told of the token, or its key alone for one that answers a
    /// pending liveliness get (`TokenNews::key_room`).
    pub(super) news: wz_session_core::declare::liveliness_subscriber::TokenNews,
    /// Whether the token answers an Interest with what a group's member that returned holds
    /// (`DirectSink::answers_a_return`): its loss told it gone.
    #[cfg(feature = "group")]
    pub(super) returned: bool,
    /// Whether it answers one with what a group's member said that this node lost, or that its loss
    /// told gone (`DirectSink::answers_a_return`): news to every row.
    #[cfg(feature = "group")]
    pub(super) owed: bool,
}

#[cfg(feature = "liveliness")]
impl Default for TokenRoom {
    fn default() -> Self {
        Self {
            lent: TokenLent::Nothing,
            news: wz_session_core::declare::liveliness_subscriber::TokenNews::default(),
            #[cfg(feature = "group")]
            returned: false,
            #[cfg(feature = "group")]
            owed: false,
        }
    }
}

/// How a face reads its peer's Responses, a column of its row: the receive side of shared memory
/// where the session asks gets, nothing where it asks none. Which keys a Response may be on is the
/// tables' gate's, one for the session (`SessionTables::admit_reply`).
#[cfg(feature = "query")]
pub(super) type Replies = wz_session_core::reply::ReplyReceive;
#[cfg(not(feature = "query"))]
pub(super) type Replies = ();

/// The session half of one face's row as this engine holds it: the session core's row
/// ([`wz_session_core::face_row::FaceRow`]) of the build's storage policy, its number, the life of
/// its link and the columns of what its peer wrote and what the session asked of it. Written where
/// its record holds it and never moved: a row can be many kilobytes.
pub(super) type FaceRow = wz_session_core::face_row::FaceRow<crate::FacePolicy, Replies>;

/// The means of acknowledging the slices of shared memory a link's peer sends, shared with the link
/// that opened it (`SessionLinkActions::shm_rx_handoff`), `None` where it opened none.
#[cfg(feature = "transport-shm")]
pub(crate) type LinkHandoff = Option<alloc::sync::Arc<dyn wz_session_core::extshm::ShmHandoff>>;

/// What a face's tables read of the shared memory its peer names, as its link's session holds it:
/// whether the two negotiated it, and the means of acknowledging the peer's slices, which stays the
/// link's too: a routing node's records are read by its router alone, which acknowledges through the
/// link (`SessionLinkActions::acknowledge_shm_slice`). Read off the link's session after each
/// message of its handshake and written into the face's tables before the next record, as the
/// tokio engine restamps its registries before each dispatch: the capability only goes down when a
/// link comes up again, so a stamp kept from an earlier link would read a peer's segment it no
/// longer has the right to name.
#[cfg(feature = "transport-shm")]
pub(crate) struct ShmStamp {
    pub(crate) negotiated: bool,
    /// The protocols the peer's reader resolves, `None` while no list is known: what a put counts
    /// the faces it sends a descriptor to by (`Session::plan_shm_uses`).
    pub(crate) protocols: Option<alloc::sync::Arc<[u32]>>,
    pub(crate) handoff: LinkHandoff,
}

#[cfg(feature = "transport-shm")]
impl ShmStamp {
    /// What a face's tables read before its link's handshake: nothing negotiated and no handoff,
    /// whatever an earlier link of the face had.
    pub(crate) const UNNEGOTIATED: Self = Self {
        negotiated: false,
        protocols: None,
        handoff: None,
    };

    /// What a group's face reads where the group is one of shared memory: every descriptor a
    /// member names, and no handoff, which nothing negotiates with a group's members.
    #[cfg(feature = "group")]
    pub(crate) const UNHANDED: Self = Self {
        negotiated: true,
        protocols: None,
        handoff: None,
    };

    /// Write it into each table of `set` that reads a payload: its subscribers', its peer's
    /// queries' and, where the session asks gets, its replies'.
    pub(crate) fn stamp(self, set: &mut FaceRow) {
        let Self {
            negotiated,
            protocols,
            handoff,
        } = self;
        set.peer.subscribers_mut().set_shm_negotiated(negotiated);
        set.peer.subscribers_mut().set_shm_peer_protocols(protocols);
        set.peer.queries.set_shm_negotiated(negotiated);
        #[cfg(feature = "query")]
        set.replies.set_shm_negotiated(negotiated);
        acknowledge_through(set, handoff);
    }
}

/// Have each table of `set` that reads a payload acknowledge the peer's slices through `handoff`.
#[cfg(feature = "transport-shm")]
fn acknowledge_through(set: &mut FaceRow, handoff: LinkHandoff) {
    set.peer
        .subscribers_mut()
        .set_shm_handoff_shared(handoff.clone());
    #[cfg(feature = "query")]
    set.replies.set_shm_handoff_shared(handoff.clone());
    set.peer.queries.set_shm_handoff_shared(handoff);
}

/// Have each table of `set` that reads a payload read the shared memory its peer names through
/// `reader`, the session's one.
#[cfg(feature = "transport-shm")]
pub(super) fn read_shm_with(
    set: &mut FaceRow,
    reader: &alloc::sync::Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync>,
) {
    set.peer
        .subscribers_mut()
        .set_shm_resolver_shared(alloc::sync::Arc::clone(reader));
    #[cfg(feature = "query")]
    set.replies
        .set_shm_resolver_shared(alloc::sync::Arc::clone(reader));
    set.peer
        .queries
        .set_shm_resolver_shared(alloc::sync::Arc::clone(reader));
}

/// Let go of what each table of `set` that reads a payload holds of the session's shared memory:
/// the reader [`read_shm_with`] installed and the handoff a [`ShmStamp`] wrote, which a row
/// released where it lies keeps otherwise, as its tables are not dropped.
#[cfg(all(feature = "transport-shm", wz_peer_pools))]
fn let_go_shm(set: &mut FaceRow) {
    set.peer.subscribers_mut().let_go_shm();
    #[cfg(feature = "query")]
    set.replies.let_go_shm();
    set.peer.queries.let_go_shm();
}

/// A face's row as its place of the face table holds it ([`FacePlace`]): the row itself, its set
/// columns written where the place lies as the face is made ([`Sets::make_set`]), and released
/// where it lies as the face goes ([`let_go_set`]).
#[repr(transparent)]
pub(crate) struct RowHold(ManuallyDrop<FaceRow>);

impl RowHold {
    /// The place of the row the hold at `at` holds: what the maker of its set columns writes.
    pub(super) fn row_at(at: *mut Self) -> *mut FaceRow {
        // A hold is its row (`repr(transparent)` over `ManuallyDrop`, itself transparent).
        at.cast::<FaceRow>()
    }
}

impl core::ops::Deref for RowHold {
    type Target = FaceRow;

    #[inline(always)]
    fn deref(&self) -> &FaceRow {
        &self.0
    }
}

impl core::ops::DerefMut for RowHold {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut FaceRow {
        &mut self.0
    }
}

impl Drop for RowHold {
    fn drop(&mut self) {
        // SAFETY: the row is being dropped with its place: it is not read again, and this is the
        // one place it is released.
        unsafe { let_go_set(self) };
    }
}

/// Release a face's row where it lies, as the face goes: one body of this crate, never inlined, so
/// the drop glue of the session's state, compiled in whichever crate names the engine's links,
/// carries no copy of the row's.
///
/// Where what the row's peer wrote lies in the session's pools (`wz_peer_pools`), the row's peer is
/// given back (`FaceRow::give_back`), which is its tables' whole release
/// (`PeerTables::forget_peer`) with what they hold of the session's shared memory
/// ([`let_go_shm`]), so no drop glue of the peer's tables is compiled.
/// Otherwise the row is dropped, with the rows its tables hold in themselves.
///
/// # Safety
///
/// The row is not used, or released, again.
#[inline(never)]
unsafe fn let_go_set(row: &mut RowHold) {
    #[cfg(wz_peer_pools)]
    {
        #[cfg(feature = "transport-shm")]
        let_go_shm(row);
        row.give_back();
    }
    // SAFETY: the caller's contract.
    #[cfg(not(wz_peer_pools))]
    unsafe {
        ManuallyDrop::drop(&mut row.0)
    };
}

/// One link of a face as its watchers are told it changed: its row and the names of its ends the
/// row names, kept as the change was made, which its ends are written from as it is told.
#[cfg(all(feature = "connectivity", wz_face_joins))]
pub(super) type JoinedLink = (
    wz_session_core::face::FaceLinkRow,
    wz_session_core::face::EndNames,
);

/// What a face's watchers are still to be told of it, a column of its place: its arrival and
/// departure not told yet, which the hand-out tells in the session's order of its faces' changes,
/// and whether the face went and its place is kept for what it still owes (`place_is_owed`).
pub(crate) struct Told {
    /// The face's arrival and departure its watchers are not told yet.
    #[cfg(feature = "connectivity")]
    pub(super) untold: wz_session_core::face_plane::Untold<wz_session_core::face::FaceLinkRow>,
    /// What the face's link said beyond its row, from its bring-up until the place's next link's:
    /// what both changes above are told with, as a place holds no arrival beside the departure
    /// of the face before it, and what a program that holds the link's row reads back by the place
    /// it names, while the link stands (`Telling::said_link`).
    #[cfg(any(feature = "told-link-facts", feature = "link-accessors"))]
    pub(super) said: wz_session_core::bounded::ZeroOption<wz_session_core::face::SnapshotFacts>,
    /// The arrival and the departure of one link of a face that stands its watchers are not told
    /// yet: a link that joined the face of another place, held in its own place, or the face's own
    /// link, lost while joined links carry the face. A departure holds the names its row names as
    /// they read when the link went: the place's names may name another link by its telling.
    #[cfg(all(feature = "connectivity", wz_face_joins))]
    pub(super) links: wz_session_core::face_plane::Untold<JoinedLink>,
    /// The row of the link of this place that joined the face of another, as it joined: what its
    /// arrival is told by and its departure goes as, with the names the place keeps
    /// (`FaceUp::names`), which are this link's while it stands.
    #[cfg(all(feature = "connectivity", wz_face_joins))]
    pub(super) joined: wz_session_core::bounded::ZeroOption<wz_session_core::face::FaceLinkRow>,
    /// The face went: its place, with its set, is kept for what it still owes, and holds no face
    /// any walk or lookup of the faces reads but the retraction of its lost link's tokens. Only
    /// a face taken besides the dial (`listen`) goes and keeps its place for its tokens.
    #[cfg(any(
        feature = "connectivity",
        all(feature = "liveliness", feature = "listen")
    ))]
    pub(super) departed: bool,
    /// The number of the last declaration watch declared before the face's peer ended its initial
    /// declarations, as it last ended them beside a watch: what a watch whose catch-up had not read
    /// the face then is told it by (`decl_watch::ReadFace::synced_for`).
    #[cfg(feature = "declarations-synced-event")]
    pub(super) synced_at: u32,
}

// Nothing told yet of a face that has just come, and the face has not gone.
wz_session_core::zero_empty!(Told {
    #[cfg(feature = "connectivity")]
    untold,
    #[cfg(any(feature = "told-link-facts", feature = "link-accessors"))]
    said,
    #[cfg(all(feature = "connectivity", wz_face_joins))]
    links,
    #[cfg(all(feature = "connectivity", wz_face_joins))]
    joined,
    #[cfg(any(
        feature = "connectivity",
        all(feature = "liveliness", feature = "listen")
    ))]
    departed,
    #[cfg(feature = "declarations-synced-event")]
    synced_at,
});

impl Told {
    /// Whether the face's place holds the departure of its lost link untold to the session's
    /// watchers of its faces, or of one link of a face.
    #[cfg(feature = "connectivity")]
    pub(super) fn owes_departure(&self) -> bool {
        #[cfg(wz_face_joins)]
        if self.links.owes_departure() {
            return true;
        }
        self.untold.owes_departure()
    }

    /// Whether the face went, its place kept for what it still owes.
    pub(super) fn departed(&self) -> bool {
        #[cfg(any(
            feature = "connectivity",
            all(feature = "liveliness", feature = "listen")
        ))]
        {
            self.departed
        }
        #[cfg(not(any(
            feature = "connectivity",
            all(feature = "liveliness", feature = "listen")
        )))]
        {
            false
        }
    }
}

/// Whether the place `place`, its face departed or going, is still owed: its departure untold to
/// the session's watchers of its faces, or the retraction of its lost link's tokens to the
/// liveliness subscribers, which its set holds. Its place, with the set, is kept while it is.
#[cfg(all(
    feature = "listen",
    any(feature = "connectivity", feature = "liveliness")
))]
pub(super) fn place_is_owed<Rec: RowParts>(place: &FacePlace<Rec>) -> bool {
    #[cfg(feature = "connectivity")]
    let untold = place.told.owes_departure();
    #[cfg(not(feature = "connectivity"))]
    let untold = false;
    #[cfg(feature = "liveliness")]
    let retracting = place.row.retracting;
    #[cfg(not(feature = "liveliness"))]
    let retracting = false;
    untold || retracting
}

/// Whether `place` is a departed face's that is owed nothing (`place_is_owed`): what lets it go,
/// its set with it.
#[cfg(all(
    feature = "listen",
    any(feature = "connectivity", feature = "liveliness")
))]
pub(super) fn place_is_spent<Rec: RowParts>(place: &FacePlace<Rec>) -> bool {
    place.told.departed && !place_is_owed(place)
}

/// The parts of the rows of this engine's face table: each row's session half and what its
/// watchers are still to be told are the engine's ([`RowHold`], [`Told`]), and what is kept of the
/// face's link beside them is named by whoever lays the table out, none of it read by a dispatch.
pub(super) trait RowParts:
    PeerParts<
        Row = RowHold,
        Told = Told,
        Life = wz_session_core::link_life::FaceLife,
        Up = wz_session_core::face_table::FaceUp,
        Replay: Default,
        Facts: Default + ZeroEmpty,
        Ingress: Default,
        Lost: Default,
    > + FaceGroups
{
}

impl<
        K: PeerParts<
                Row = RowHold,
                Told = Told,
                Life = wz_session_core::link_life::FaceLife,
                Up = wz_session_core::face_table::FaceUp,
                Replay: Default,
                Facts: Default + ZeroEmpty,
                Ingress: Default,
                Lost: Default,
            > + FaceGroups,
    > RowParts for K
{
}

/// The groups' store of the session's table of faces, as the parts of its links' rows name it:
/// what each of its places holds and where they lie ([`FaceTable`]'s groups' store). An engine
/// that joins no group names a store of no place.
pub(super) trait FaceGroups {
    /// What a group's place holds: the group's row.
    type Place;
    /// Where the groups' rows lie, one after another, as their owner made them.
    type Store: wz_session_core::face_table::PlaceStore<Self::Place>;

    /// The store of no place, which the table is written over before the groups' rows are made
    /// (`FaceTable::replace_group_store`).
    fn no_groups() -> Self::Store;

    /// The node whose declarations the rows of the face at place `at` of `faces` hold under the tag
    /// `sender` (`wire_id::entity_sender`): a link's one peer under 0, the group's member of that tag
    /// under another. `None` where none stands.
    #[cfg(any(all(feature = "liveliness", wz_counts_others), feature = "group"))]
    fn node_at(faces: &FaceTable<Self>, at: usize, sender: u64) -> Option<SessionZid>
    where
        Self: RowParts + Sized,
    {
        let _ = (faces, at, sender);
        None
    }

    /// The tag the rows of the face at place `at` of `faces` hold the declarations of `node` under:
    /// what [`Self::node_at`] reads it back by. A node may stand at more than one address of a group,
    /// each of a tag of its own: the first past `after`.
    #[cfg(any(all(feature = "liveliness", wz_counts_others), feature = "group"))]
    fn tag_at(
        faces: &FaceTable<Self>,
        at: usize,
        node: &SessionZid,
        after: Option<u64>,
    ) -> Option<u64>
    where
        Self: RowParts + Sized,
    {
        Self::node_at(faces, at, 0)
            .filter(|held| after.is_none() && held == node)
            .map(|_| 0)
    }

    /// The tag past `after` of another address the node that says a record of the face at place `at` of
    /// `faces` under the tag `sender` stands at there.
    #[cfg(all(feature = "group", feature = "query"))]
    fn tag_beside(
        faces: &FaceTable<Self>,
        at: usize,
        sender: u64,
        after: Option<u64>,
    ) -> Option<u64>
    where
        Self: RowParts + Sized,
    {
        let _ = (faces, at, sender, after);
        None
    }
}

/// One place of the session's face table: the face's row, what its watchers are still to be told
/// of it, and what the engine keeps of the face's link beside them, laid out by `Rec`.
pub(super) type FacePlace<Rec> = PeerLocked<Rec>;

/// The parts of the rows of a face table that keeps nothing of a link beside each row's session
/// half and what its watchers are still to be told: what names the parts of a session's state no
/// engine's links take part in, and the table a test makes.
pub(crate) struct LinklessParts;

impl PeerParts for LinklessParts {
    type Row = RowHold;
    type Told = Told;
    type Placed = ();
    type Made = core::convert::Infallible;
    type Dial = ();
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

/// A table no engine's links take part in joins no group.
impl FaceGroups for LinklessParts {
    type Place = ();
    type Store = wz_session_core::face_table::NoPlaces;

    fn no_groups() -> Self::Store {
        wz_session_core::face_table::NoPlaces
    }
}

/// Where the places of the session's table of faces lie: each is the locked part of its face's
/// row (`PeerRow::locked_at`), so a face's place and its row are one. The rows lie in the blocks
/// of the face table's span, or inline in the engine's place where the build holds its dial role's
/// face alone (`direct::FaceSlots`).
pub(super) type FacePlaceStore<Rec> = Strided<PeerLocked<Rec>>;

/// See the forms that make their rows at run time: the region's one face.
pub(super) const FACE_PLACES: usize = FACE_SETS;

/// The session's table of its faces (`SessionParts::Faces`): each face's row by its place, the
/// kind of face each place holds, and what its watchers are still to be told. Found by the face's
/// place and id ([`HeldFace`]) by every dispatch, which reaches it through the face table's trait
/// ([`FaceSets`]), and by the link machine, which reads each face's life by its place. A group's
/// members are no rows of it: they are the rows of the group's member table, which its face holds
/// (`group::GroupFace`).
pub(super) type FaceTable<Rec> = wz_session_core::face_table::FaceTable<
    FacePlace<Rec>,
    FacePlaceStore<Rec>,
    FACE_PLACES,
    Sets,
    <Rec as FaceGroups>::Place,
    <Rec as FaceGroups>::Store,
>;

/// Write in `place` the place of face `id` of the face table: its row's set columns by `make_row`,
/// then the face's number and its life of `role` over `endpoints` endpoints counted in `times`,
/// and the link `link` it is numbered by (`link_sets`), which its peer's messages are heard
/// through for as long as the face stands; nothing told of the face yet, no link and no dial, held
/// as a face by `held`. Each column is written where the place lies, so no frame holds the row.
///
/// # Safety
/// `make_row` writes the set columns of the row it is handed whole, or they lie written there
/// already (a region's row, written at the open), and nothing else reaches the place.
pub(super) unsafe fn make_place<Rec: RowParts>(
    place: &mut MaybeUninit<FacePlace<Rec>>,
    face: HeldFace,
    life: (LinkTimes, LinkRole, usize),
    link: wz_session_core::link_restriction::FaceLink,
    held: bool,
    make_row: impl FnOnce(&mut MaybeUninit<RowHold>),
) {
    let (times, role, endpoints) = life;
    let at = place.as_mut_ptr();
    // SAFETY: the caller's contract; the row's set columns are written by `make_row` (a
    // `MaybeUninit<T>` has the layout of `T`), then its number and life by `write_face` and every
    // other part by `write_parts`, which make the place whole.
    unsafe {
        let row = PeerLocked::row_at(at);
        make_row(&mut *row.cast::<MaybeUninit<RowHold>>());
        PeerLocked::write_face(at, face.id(), times, role, endpoints);
        let set = &mut *RowHold::row_at(row);
        super::link_sets::set_face_link(set, link);
        set.peer.set_place(face.at());
        PeerLocked::write_parts(at, held);
    }
}

/// Whether the place `place` holds face `id` for it: a place kept for its departed face holds
/// none.
fn holds<Rec: RowParts>(place: &FacePlace<Rec>, id: FaceId) -> bool {
    !place.told.departed() && place.id == id
}

/// The held places of a face table whose face is not departed, each with its place: what every
/// walk of the faces' rows reads ([`FaceSets`]).
struct Standing<'a, Rec: PeerParts> {
    held: wz_session_core::face_table::Held<'a, FacePlace<Rec>, FacePlaceStore<Rec>>,
}

impl<'a, Rec: RowParts> Iterator for Standing<'a, Rec> {
    type Item = (usize, &'a FacePlace<Rec>);

    // Out of line: every walk of the rows steps through this one body, which passes over a place
    // kept for its departed face, so no walk carries a filter of its own.
    #[inline(never)]
    fn next(&mut self) -> Option<Self::Item> {
        self.held.find(|(_, place)| !place.told.departed())
    }
}

/// The faces' rows of `table` that stand, not departed ([`Standing`]).
fn standing<Rec: RowParts>(table: &FaceTable<Rec>) -> Standing<'_, Rec> {
    Standing {
        held: table.held_places(),
    }
}

/// The face table as a dispatch reaches it ([`FaceSets`]): each face's row at its place, where the
/// place holds that face and was not kept for its departure untold.
impl<Rec: RowParts> FaceSets for FaceTable<Rec> {
    #[cfg(wz_face_set_reads)]
    fn set(&self, face: HeldFace) -> Option<&FaceRow> {
        self.get(face.at())
            .filter(|place| holds(place, face.id()))
            .map(|place| &*place.row)
    }

    fn set_mut(&mut self, face: HeldFace) -> Option<&mut FaceRow> {
        self.get_mut(face.at())
            .filter(|place| holds(place, face.id()))
            .map(|place| &mut *place.row)
    }

    #[cfg(feature = "declarations-synced-event")]
    fn keep_synced(&mut self, face: HeldFace, number: u32) {
        let place = self.get_mut(face.at());
        if let Some(place) = place.filter(|place| holds(place, face.id())) {
            place.told.synced_at = number;
        }
    }

    // Written into its one caller (`ControlParts::with_face`), as the body `with` is written into it:
    // a frame for either is one more call for every Declare read.
    #[inline(always)]
    fn split_with(
        &mut self,
        face: HeldFace,
        with: impl FnOnce(&mut FaceRow, OtherFaces<'_>),
    ) -> bool {
        // Read where the table answered it: the places beside are no copy a record pays for.
        let mut split = self.split_mut(face.at());
        let Some((place, beside)) = &mut split else {
            core::hint::cold_path();
            return false;
        };
        if !holds(place, face.id()) {
            core::hint::cold_path();
            return false;
        }
        // A build that adds no face holds none beside the dial role's, and one without the Declare
        // holds nothing of a peer's: their verdicts count none.
        #[cfg(wz_counts_others)]
        let beside = |mut holds: HoldsFace<'_>| {
            beside
                .clone()
                .filter(|place| !place.told.departed())
                .any(|place| holds.call(&place.row))
        };
        #[cfg(wz_counts_others)]
        let others = Others(OtherSets::new(&beside));
        #[cfg(not(wz_counts_others))]
        let others = {
            let _ = beside;
            NoOtherPeers
        };
        with(&mut place.row, others);
        true
    }

    // Out of line: each reader of a face by its id inlined the walk of the held places.
    #[inline(never)]
    fn held(&self, id: FaceId) -> HeldFace {
        let at = standing(self)
            .find(|(_, place)| place.id == id)
            .map(|(at, _)| at);
        HeldFace::new(at.unwrap_or(usize::MAX), id)
    }

    // Out of line: each walk of the faces inlined the walk of the held places and the filter.
    #[inline(never)]
    #[cfg(wz_walks_face_sets)]
    fn each(&self, mut each: OnFace<'_>) {
        for (at, place) in standing(self) {
            each.call(at, &place.row);
        }
    }

    // Out of line, as `each` is: every reader of a verdict asks this one walk.
    #[inline(never)]
    fn any_declares(&self, plane: Plane, keyexpr: &str, rule: KeyRule, equals: FaceMarks) -> bool {
        standing(self)
            .any(|(at, place)| face_declares(&place.row, plane, keyexpr, rule_at(at, rule, equals)))
    }

    // Out of line, as `any_declares` is.
    #[inline(never)]
    fn any_untold(
        &self,
        links: wz_session_core::link_restriction::RowLinks,
        told_all: ToldAll,
        asked: impl Fn(usize) -> bool,
    ) -> bool {
        standing(self).any(|(at, place)| {
            place.held
                && matches!(
                    place.life.phase(),
                    wz_session_core::link_life::LinkPhase::Up
                )
                && links.admits(super::link_sets::face_link(&place.row))
                && !face_told_all(&place.row, at, told_all)
                && asked(at)
        })
    }

    // Out of line, as `any_untold` is.
    #[cfg(feature = "link-write-filter")]
    #[inline(never)]
    fn any_unfiltered(
        &self,
        links: wz_session_core::link_restriction::RowLinks,
        asked: impl Fn(usize) -> bool,
    ) -> bool {
        standing(self).any(|(at, place)| {
            place.held
                && matches!(
                    place.life.phase(),
                    wz_session_core::link_life::LinkPhase::Up
                )
                && links.admits(super::link_sets::face_link(&place.row))
                && place.row.write_filter
                    == Some(wz_session_core::link_settings::LinkWriteFilter::Off)
                && asked(at)
        })
    }

    #[cfg(all(feature = "group", feature = "query"))]
    fn tag_beside(&self, at: usize, sender: u64, after: Option<u64>) -> Option<u64> {
        Rec::tag_beside(self, at, sender, after)
    }

    // Out of line: the node of a group's member lies behind its table, and three walks begin with it.
    #[cfg(all(feature = "liveliness", wz_counts_others))]
    #[inline(never)]
    fn said_token(&self, token: (usize, u64)) -> SaidToken {
        let (at, id) = token;
        let sender = wz_session_core::wire_id::entity_sender(id);
        SaidToken {
            token,
            node: Rec::node_at(self, at, sender),
        }
    }

    // Out of line: asked of a token whose key another row of the session holds, which few are.
    #[cfg(all(feature = "liveliness", wz_counts_others))]
    #[inline(never)]
    fn token_beside(
        &self,
        said: &SaidToken,
        (other, mut after): (usize, Option<u64>),
    ) -> Option<u64> {
        use wz_session_core::wire_id::{entity_sender, sender_entity_id};
        let (at, id) = said.token;
        let sender = entity_sender(id);
        // A link's one peer has one tag.
        if other == at && sender == 0 {
            return None;
        }
        let own = sender_entity_id(0, id);
        // The node of a lost link is said by nothing any more, and its tokens stand until each is
        // told gone: one of the same id on the same key is taken as the same token, which its key
        // being alive or gone is told of once.
        if self.get(other)?.row.retracting {
            return after.is_none().then_some(own);
        }
        let node = said.node.as_ref()?;
        loop {
            let tag = Rec::tag_at(self, other, node, after)?;
            if (other, tag) != (at, sender) {
                return Some(sender_entity_id(tag, own));
            }
            after = Some(tag);
        }
    }

    #[cfg(feature = "liveliness")]
    fn next_standing(&self, from: usize) -> Option<(usize, &FaceRow)> {
        let mut places = Standing {
            held: self.held_places_from(from),
        };
        places.next().map(|(at, place)| (at, &*place.row))
    }

    #[cfg(feature = "liveliness")]
    fn any_tokens(&self, links: wz_session_core::link_restriction::RowLinks) -> bool {
        standing(self).any(|(_, place)| face_holds_tokens(&place.row, links))
    }

    // Out of line: the one walk of every caller that asks.
    #[cfg(feature = "liveliness")]
    #[inline(never)]
    fn retracting(&self) -> bool {
        self.taken()
            .any(|(at, _)| self.get(at).is_some_and(|place| place.row.retracting))
    }

    #[cfg(feature = "liveliness")]
    fn each_retracting(&mut self, mut each: OnRetracting<'_>) {
        for at in 0..self.places() {
            if let Some(place) = self.get_mut(at).filter(|place| place.row.retracting) {
                if !each.call(at, &mut place.row) {
                    return;
                }
            }
        }
    }
}

#[cfg(wz_walks_face_sets)]
wz_session_core::thin_fn_mut! {
    /// What [`FaceSets::each`] hands each face's place and set.
    pub(super) struct OnFace: FnMut(at: usize, set: &FaceRow);
}

#[cfg(feature = "liveliness")]
wz_session_core::thin_fn_mut! {
    /// What [`FaceSets::each_retracting`] hands each set that owes retractions, to write, with its
    /// place: whether to go on.
    pub(super) struct OnRetracting: FnMut(at: usize, set: &mut FaceRow) -> bool;
}

/// A token as a walk of the other faces looks for it there ([`FaceSets::token_beside`]).
#[cfg(all(feature = "liveliness", wz_counts_others))]
#[derive(Clone, Copy)]
pub(super) struct SaidToken {
    /// The place of the face it was declared on and the id the rows there hold it under.
    token: (usize, u64),
    /// The node that declared it ([`FaceGroups::node_at`]), read once for the whole walk.
    node: Option<SessionZid>,
}

/// The face table as a dispatch reaches it: each face's row at its place, found by the face's place
/// and id ([`HeldFace`]), and the faces held beside it. A face whose place is kept for its
/// departure untold holds no row any walk or lookup reads.
pub(super) trait FaceSets {
    /// The set of the face `face` names, while that face holds its place: read by the gets' legs
    /// (`query`) and the synced event.
    #[cfg(wz_face_set_reads)]
    fn set(&self, face: HeldFace) -> Option<&FaceRow>;

    /// The set of the face `face` names, to write, while that face holds its place.
    fn set_mut(&mut self, face: HeldFace) -> Option<&mut FaceRow>;

    /// Keep `number`, the last declaration watch's, of the face `face` names, as its peer ended its
    /// initial declarations ([`Told::synced_at`]).
    #[cfg(feature = "declarations-synced-event")]
    fn keep_synced(&mut self, face: HeldFace, number: u32);

    /// Hand `with` the set of the face `face` names, to write, and the sets of the other faces
    /// the table holds, to read: whether that face holds its place, `with` not run where not.
    fn split_with(
        &mut self,
        face: HeldFace,
        with: impl FnOnce(&mut FaceRow, OtherFaces<'_>),
    ) -> bool;

    /// The key face `id` is found by while the table holds it: one that finds no set for a face it
    /// does not hold.
    fn held(&self, id: FaceId) -> HeldFace;

    /// Hand `each` the set of every face the table holds, with the face's place, in the order of
    /// their places, the dial role's first.
    #[cfg(wz_walks_face_sets)]
    fn each(&self, each: OnFace<'_>);

    /// Whether the peer of any face the table holds declared what `plane` counts on `keyexpr`, its
    /// key read as `rule` says ([`face_declares`]), and by equality at the places `equals` names: the walk a write filter's verdict reads. A
    /// walk of its own, not a closure handed to [`Self::each`], which would be a body of its own
    /// called for each face.
    fn any_declares(&self, plane: Plane, keyexpr: &str, rule: KeyRule, equals: FaceMarks) -> bool;

    /// Whether the peer of a face that is up, whose link `links` admits and whose place `asked` takes, is
    /// still to say it told all it holds ([`face_told_all`]). No group's: no one member speaks for it.
    fn any_untold(
        &self,
        links: wz_session_core::link_restriction::RowLinks,
        told_all: ToldAll,
        asked: impl Fn(usize) -> bool,
    ) -> bool;

    /// Whether a face that is up, whose link `links` admits and whose place `asked` takes, is on a
    /// link that states no write is held back from it (`FaceRow::write_filter`).
    #[cfg(feature = "link-write-filter")]
    fn any_unfiltered(
        &self,
        links: wz_session_core::link_restriction::RowLinks,
        asked: impl Fn(usize) -> bool,
    ) -> bool;

    /// The token `token`, a place and the id its rows hold it under, with the node that declared it.
    #[cfg(all(feature = "liveliness", wz_counts_others))]
    fn said_token(&self, token: (usize, u64)) -> SaidToken;

    /// The id the rows of the face at the place of `at` hold the token `said` under as well: its
    /// node's own id of it, where that node stands there too, under the first of its tags there past
    /// the one of `at` ([`FaceGroups::tag_at`]).
    #[cfg(all(feature = "liveliness", wz_counts_others))]
    fn token_beside(&self, said: &SaidToken, at: (usize, Option<u64>)) -> Option<u64>;

    /// [`FaceGroups::tag_beside`] of the face at place `at`.
    #[cfg(all(feature = "group", feature = "query"))]
    fn tag_beside(&self, at: usize, sender: u64, after: Option<u64>) -> Option<u64>;

    /// The first place at or after `from` that holds a face, with the face's set: the step of a walk
    /// that goes on from a place in a later hold ([`next_known_token`]).
    #[cfg(feature = "liveliness")]
    fn next_standing(&self, from: usize) -> Option<(usize, &FaceRow)>;

    /// Whether the peer of a face `links` admits holds a token, on whatever key: what a history's
    /// walk ([`next_known_token`]) has to read, which alone meets a token's key.
    #[cfg(feature = "liveliness")]
    fn any_tokens(&self, links: wz_session_core::link_restriction::RowLinks) -> bool;

    /// Whether a set owes the liveliness subscribers the retraction of a lost link's tokens: a
    /// held face's, or one a departed face's place keeps until every one is handed.
    #[cfg(feature = "liveliness")]
    fn retracting(&self) -> bool;

    /// Each set that owes the liveliness subscribers the retraction of a lost link's tokens, a
    /// held face's or one its departed face's place keeps, in the order of the places, to write
    /// with its place, until `each` answers `false`. A build without liveliness owes none.
    #[cfg(feature = "liveliness")]
    fn each_retracting(&mut self, each: OnRetracting<'_>);
}

#[cfg(wz_counts_others)]
wz_session_core::thin_fn_mut! {
    /// What a verdict asks of each face beside the one a call acts on.
    pub(super) struct HoldsFace: FnMut(face: &FaceRow) -> bool;
}

#[cfg(wz_counts_others)]
wz_session_core::thin_fn! {
    /// The sets of the faces held beside the one a call acts on, which the matching verdicts of
    /// that call count, the face table's rows but the caller's: whether `holds` answers `true`
    /// of any of them.
    pub(super) struct OtherSets: Fn(holds: HoldsFace<'_>) -> bool;
}

/// The faces other than the one a call acts on, as the session core's verdicts read them
/// ([`OtherSets`]).
#[cfg(wz_counts_others)]
pub(super) struct Others<'a>(OtherSets<'a>);

#[cfg(wz_counts_others)]
impl OtherPeers for Others<'_> {
    fn subscribes(
        &self,
        criterion: &wz_session_core::declare::subscriber::PublisherCriterion,
    ) -> bool {
        self.0.call(HoldsFace::new(&mut |face| {
            face.peer.remote_subscribers().has_matching_for(criterion)
        }))
    }

    // Without a querier or a queryable the faces hold no queryable a peer declared, and the
    // trait's own answer (none) is this engine's.
    #[cfg(any(feature = "query", feature = "queryable"))]
    fn answers(&self, criterion: &wz_session_core::declare::queryable::QuerierCriterion) -> bool {
        self.0.call(HoldsFace::new(&mut |face| {
            face.peer.remote_queryables().has_matching_for(criterion)
        }))
    }
}

/// The other faces of a call, as the verdicts of a build that adds faces count them.
#[cfg(wz_counts_others)]
type OtherFaces<'a> = Others<'a>;

/// See the form of a build that adds faces: a session of its dial role's face alone has no face
/// beside the caller's, and its verdicts count none.
#[cfg(not(wz_counts_others))]
type OtherFaces<'a> = NoOtherPeers;

// What builds each face's set where its record lies, in each form of the session's tables.
pub(crate) mod placed;
mod sets;

/// The faces a session whose shape the build fixes holds: the dial role's alone where it takes no
/// face beside it, and every face the build admits where faces come and go (`wz_face_spans`).
/// What its region keeps a place and a set's header of each face's for, and a place of its room
/// (`RegistryRegion`, `StatePlaces`).
#[cfg(not(wz_face_spans))]
pub(in crate::engine) const FACE_SETS: usize = 1;
/// See the form of a session of its dial role's face alone.
#[cfg(wz_face_spans)]
pub(in crate::engine) const FACE_SETS: usize = crate::arena::MAX_FACE_SETS;

/// A face as the dispatch of its link or group names it: its place in the face table and its id,
/// read once as the dispatch is made ([`FaceSets::held`]). The set at the place is the face's while
/// the record there is that face's, so the key of a face that went finds nothing, whichever face
/// holds the place since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HeldFace {
    at: usize,
    id: FaceId,
}

impl HeldFace {
    /// The key of face `id` whose record lies at place `at`.
    pub(super) const fn new(at: usize, id: FaceId) -> Self {
        Self { at, id }
    }

    /// The face's place in the face table.
    pub(super) const fn at(&self) -> usize {
        self.at
    }

    /// The face's id.
    pub(super) const fn id(&self) -> FaceId {
        self.id
    }
}

/// Where a walk of the tokens the session knows stands ([`next_known_token`]): the place of the face
/// whose peer's tokens it reads now, or the row of the session's own it reads on from
/// ([`OWN_TOKENS`]), and the last token read there.
#[cfg(feature = "liveliness")]
#[derive(Clone, Copy)]
#[cfg_attr(wz_own_snapshot, derive(PartialEq, Eq))]
pub(super) struct HistoryCursor {
    place: usize,
    after: Option<u64>,
}

#[cfg(feature = "liveliness")]
impl HistoryCursor {
    /// A walk before its first token.
    pub(super) const START: Self = Self {
        #[cfg(feature = "liveliness-to-self")]
        place: OWN_TOKENS,
        #[cfg(not(feature = "liveliness-to-self"))]
        place: 0,
        after: None,
    };

    /// The id of the token the walk read last, `0` before its first.
    pub(super) fn token_id(&self) -> u64 {
        self.after.unwrap_or(0)
    }
}

/// The key a record names, as the hand of one the lent form does not represent reads it
/// (`Dispatch::long_key`).
#[cfg(any(feature = "push", feature = "queryable", feature = "query"))]
pub(super) enum LongKeyRead {
    /// It names none the session knows.
    Unnamed,
    /// It is read where it lies, or fits the row it is composed in.
    Short,
    /// It is of `len` bytes, for which the session's key arena has no room. A Request refused for it
    /// has its key measured before it is held (`Dispatch::refuse_long`), so its dispatch reads none.
    NoRoom {
        #[cfg(any(feature = "push", feature = "query"))]
        len: usize,
    },
    /// It is past that row, and held until it is given back.
    Long(wz_session_core::key_arena::LongKey),
}

/// A walk of the tokens the session knows that hands each to a callback, a token a hold
/// ([`Self::step`]): where it stands, and the key of the token it read last. The key is copied
/// here because the callback runs with no lock held, and a peer's token pins nothing: another
/// thread's read of its Undeclare lets go of the key under a callback still reading it.
#[cfg(feature = "liveliness")]
pub(super) struct KnownWalk {
    at: HistoryCursor,
    // Written only as far as each key's bytes, and bounded by a room read as data: no copy of a
    // key is compiled to the build's longest.
    key: wz_session_core::bounded::PlacedText<{ wz_session_core::caps::MAX_KEYEXPR_BYTES }>,
    /// The key where it is past that buffer: one more holder of what the session's key arena keeps of
    /// it, given back before the next is read ([`Self::let_go`]).
    long: wz_session_core::key_arena::LongPlace,
}

#[cfg(feature = "liveliness")]
impl KnownWalk {
    /// The walk before its first token.
    pub(super) const fn new() -> Self {
        Self {
            at: HistoryCursor::START,
            key: wz_session_core::bounded::PlacedText::new(),
            long: wz_session_core::key_arena::LongPlace::new(),
        }
    }

    /// Give back to `keys`, the session's, what the walk holds of the token it read last: what each
    /// step does first, and whoever leaves the walk before its end.
    #[inline]
    pub(super) fn let_go(&mut self, keys: &LentKeys) {
        if let Some(long) = self.long.take() {
            KeyMaker::give_back(keys, long);
        }
    }

    /// Read the session's own tokens on from the row `from` of the table of entities: what a snapshot's
    /// row says before each step (`GetRow::own_tokens_ahead`), as another thread may have handed some
    /// since the last. For none, read the peers' from the first face on.
    #[cfg(wz_own_snapshot)]
    pub(super) fn own_from(&mut self, from: Option<usize>) {
        self.at = HistoryCursor {
            place: from.map_or(0, |row| OWN_TOKENS | row),
            after: None,
        };
    }

    /// Whether the walk is not past the session's own tokens.
    #[cfg(wz_own_snapshot)]
    pub(super) const fn reads_own(&self) -> bool {
        self.at.place & OWN_TOKENS != 0
    }

    /// The row the session's own tokens are read on from past the one read last; `None` where the
    /// walk is past them.
    #[cfg(wz_own_snapshot)]
    pub(super) fn own_past(&self) -> Option<usize> {
        self.reads_own().then_some(self.at.place & !OWN_TOKENS)
    }

    /// Read into the walk the next token on the key the row of the snapshot `get`, asked under the
    /// Interest id `asked`, keeps: whether there was one. While the walk is not past the session's own
    /// ([`Self::reads_own`]), the next of those the snapshot was not handed yet, from where its row says;
    /// then the next the peers of the faces at `places` declared. One the session answers itself, whose
    /// own tokens are read or were all handed to it, or are none, is handed no key again, and of the
    /// tokens that stood as it was asked.
    #[cfg(feature = "liveliness-get")]
    pub(super) fn step_snapshot<Abi: EngineCallbacks>(
        &mut self,
        app: &App<Abi>,
        faces: &impl FaceSets,
        keys: &LentKeys,
        (asked, get): (wz_session_core::wire_id::EntityId, PendingGetHandle),
        places: &LinkLegs,
    ) -> bool {
        #[cfg(wz_own_snapshot)]
        let own = self.reads_own();
        let Some((row, key)) = app
            .tables
            .kept_pending_get(get)
            .and_then(|row| Some((row, row.asked_key()?)))
        else {
            self.let_go(keys);
            return false;
        };
        let known = KnownTokens {
            places: Some(places),
            ..KnownTokens::of_faces(
                AskedKey::new(key),
                wz_session_core::link_restriction::RowLinks::ANY,
            )
        };
        #[cfg(wz_own_snapshot)]
        let known = if own || row.own_tokens_handed() {
            KnownTokens {
                places: Some(if own { &LinkLegs::NONE } else { places }),
                own: true,
                keys_once: true,
                given: asked,
                ..known
            }
        } else {
            known
        };
        #[cfg(wz_own_snapshot)]
        if own {
            let Some(from) = row.own_tokens_ahead() else {
                self.let_go(keys);
                return false;
            };
            self.own_from(Some(from));
        }
        #[cfg(not(wz_own_snapshot))]
        let _ = (row, asked);
        self.step(app, faces, keys, known)
    }

    /// Read the next token of `known` ([`next_known_token`]) into the walk: whether there was one.
    // Out of line: a history's pin and a snapshot's hand-out both step by it.
    #[inline(never)]
    pub(super) fn step<Abi: EngineCallbacks>(
        &mut self,
        app: &App<Abi>,
        faces: &impl FaceSets,
        keys: &LentKeys,
        known: KnownTokens<'_>,
    ) -> bool {
        self.let_go(keys);
        while let Some(key) = next_known_token(app, faces, keys, known, &mut self.at) {
            if self.hold(keys, key) {
                return true;
            }
        }
        false
    }

    /// Take the token `token_id` on `key`, read of the keys a history was given as its subscriber
    /// was declared, as the one read last: whether its key was held.
    #[cfg(feature = "liveliness-by-key")]
    pub(super) fn take(&mut self, keys: &LentKeys, token_id: u64, key: &str) -> bool {
        self.let_go(keys);
        self.at.after = Some(token_id);
        self.hold(keys, key)
    }

    fn hold(&mut self, keys: &LentKeys, key: &str) -> bool {
        self.key.clear();
        self.key.push_str(key).is_ok() || self.hold_long(keys, key)
    }

    #[cold]
    #[inline(never)]
    fn hold_long(&mut self, keys: &LentKeys, key: &str) -> bool {
        wz_session_core::caps::PEER_KEYS_RUN_LONGER
            && self.long.put(KeyMaker::joined(keys, key, ""))
    }

    /// Where the walk stands: at the token it read last.
    pub(super) const fn at(&self) -> HistoryCursor {
        self.at
    }

    /// The key of the token it read last.
    pub(super) fn key(&self) -> &str {
        match self.long.text() {
            Some(key) => key,
            None => self.key.as_str(),
        }
    }
}

/// The bit of a walk's place that says it reads the session's own tokens ([`next_known_token`]), the
/// bits under it the row it reads on from: no place of the face table has it.
#[cfg(feature = "liveliness-to-self")]
const OWN_TOKENS: usize = 1 << (usize::BITS - 1);

/// The token a piece of news tells of, as `EngineState::key_holders` passes it over.
#[cfg(feature = "liveliness-by-key")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TokenAt {
    /// The one the peer of the face at this place holds under this id.
    Face(usize, u64),
    /// The session's own of this id.
    Own(u64),
}

/// What the application's tables hold on this engine: the heap profile's registrations, but for
/// the session's own subscribers and queryables, which are rows of the session's one table set,
/// each row's callback the engine's whole record of it ([`SubscriberRow`], the queryable's row),
/// not a closure over the engine's own.
pub(super) struct CoopSinks<Abi>(core::marker::PhantomData<fn() -> Abi>);

impl<Abi: EngineCallbacks> ObserverSinks for CoopSinks<Abi> {
    type Subscriber = SubscriberRow<Abi>;
    type SubscriberId = wz_session_core::session_tables::SubscriberHandle;
    type QueryableId = wz_session_core::session_tables::QueryableHandle;
    type LivelinessSubscriber =
        <super::CoopRows<Abi> as wz_session_core::session_tables::RowCallbacks>::LivelinessSubscriber;
    type LivelinessSubscriberId = wz_session_core::session_tables::LivelinessSubscriberHandle;
    type Delivery = DispatchDelivery<Abi>;
    type Tables<P: wz_session_core::bounded::Storage> =
        wz_session_core::session_tables::SessionTables<super::CoopRows<Abi>, P>;
    type Queryable =
        <super::CoopRows<Abi> as wz_session_core::session_tables::RowCallbacks>::Queryable;
    // The program's watches of what the peers declare (`decl_watch`) are the only observers this
    // engine installs, each held in its row of an observer list; a build with none holds none, so
    // its observer lists are of a sink that cannot be made and hold nothing to drop or free. With
    // `tracing-spans` the tables' own observer opens the spans of what a session that is no node
    // registers (`routing_spans`).
    #[cfg(all(
        any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ),
        not(feature = "tracing-spans")
    ))]
    type Declared = WatchObserver<<Abi as wz_session_core::callbacks::AbiCallbacks>::DeclWatch>;
    #[cfg(all(
        any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ),
        feature = "tracing-spans"
    ))]
    type Declared = super::routing_spans::Spans<
        WatchObserver<<Abi as wz_session_core::callbacks::AbiCallbacks>::DeclWatch>,
    >;
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    type Undeclared = WatchObserver<<Abi as wz_session_core::callbacks::AbiCallbacks>::DeclWatch>;
    #[cfg(all(
        not(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        )),
        not(feature = "tracing-spans")
    ))]
    type Declared = NoSink;
    #[cfg(all(
        not(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        )),
        feature = "tracing-spans"
    ))]
    type Declared = super::routing_spans::Spans<NoSink>;
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    type Undeclared = NoSink;
}

/// The sink of the application layer's own matching watches, which this engine registers none
/// in: its matching listeners are rows of the session's tables, read as a hold judges their
/// filters (`SessionTables::matching_moved`), so no value of it is ever made and its watch lists
/// stay empty.
pub(super) enum NoWatch {}

impl MatchingSink for NoWatch {
    fn on_matching_changed(&mut self, _matching: bool) {
        match *self {}
    }

    const WATCHES: bool = false;
}

/// What the application registered on the session: its tables' rows lent from the session's
/// arena at its open, each as many as the limit the open resolved.
pub(super) type App<Abi> = SlotObserverOf<CoopSinks<Abi>, RowPolicy, NoWatch>;

/// The application's half of the session as its state holds it ([`App`]): a field of the state
/// of its own, dropped after the faces' records, whose sets read the keys it holds, and before
/// the state's other parts. The engine is generic over its links, so the crate that names
/// them drops the state, and a type's drop glue is instantiated anew in every crate that drops it:
/// the application's tables, the most of that glue, are let go of by one body of this crate instead
/// ([`let_go`]). A `Drop` of the hold alone would not do it: the glue of its field would still
/// follow it in the dropping crate, so the tables are held in `ManuallyDrop`.
pub(super) struct AppHold<Abi: EngineCallbacks> {
    app: ManuallyDrop<App<Abi>>,
}

impl<Abi: EngineCallbacks> core::ops::Deref for AppHold<Abi> {
    type Target = App<Abi>;

    fn deref(&self) -> &App<Abi> {
        &self.app
    }
}

impl<Abi: EngineCallbacks> core::ops::DerefMut for AppHold<Abi> {
    fn deref_mut(&mut self) -> &mut App<Abi> {
        &mut self.app
    }
}

impl<Abi: EngineCallbacks> Drop for AppHold<Abi> {
    fn drop(&mut self) {
        // SAFETY: the hold is being dropped: its tables are not read again, and this is the one
        // place they are dropped.
        unsafe { let_go(&mut self.app) };
    }
}

/// What a dispatch of a face is handed: the session's state, whose table of faces, application's
/// half, gets, departed part, declaration watches and delivery it reaches, borrowed for the
/// dispatch: one borrow, however many of the state's parts it reads. One type, the engine's own
/// state's, so its methods are compiled once, in this crate.
pub(super) struct Dispatch<'a, Rec: RowParts, Abi: EngineCallbacks, Eng = (), Held = ()> {
    /// The session's state.
    pub(super) state: &'a mut super::SessionState<Rec, Abi, Eng, Held>,
}

impl<'a, Rec: RowParts, Abi: EngineCallbacks, Eng, Held> Dispatch<'a, Rec, Abi, Eng, Held> {
    /// The dispatch of the session's state `state`.
    pub(super) fn over(state: &'a mut super::SessionState<Rec, Abi, Eng, Held>) -> Self {
        Self { state }
    }

    /// The parts of the state the control arms of a face's records read (`ControlParts`),
    /// borrowed for one call.
    pub(super) fn control(&mut self) -> ControlParts<'_, Abi, FaceTable<Rec>> {
        let SessionState {
            faces,
            app,
            delivery,
            matching,
            decl_watches,
            #[cfg(feature = "liveliness")]
            departed,
            ..
        } = &mut *self.state;
        ControlParts {
            faces,
            app,
            delivery,
            matching,
            decl_watches,
            #[cfg(feature = "liveliness")]
            departed,
        }
    }
}

/// The declaration watches a session's state holds of the callbacks `Abi`, whatever engine holds
/// the state.
type DeclWatchesOf<Abi> =
    <super::CoopSession<LinklessParts, Abi> as wz_session_core::session_state::SessionParts>::DeclWatches;

/// The parts of a session's state the control arms of a face's records read: the faces' sets, the
/// application's half, the delivery, where the matching listeners were last read, and the
/// declaration watches, and what the lost links' tokens still owe. None of them names the engine's
/// links, its clock or its half, so an arm written over them is one body for every engine that
/// holds the state.
pub(super) struct ControlParts<'a, Abi: EngineCallbacks, F> {
    faces: &'a mut F,
    app: &'a mut App<Abi>,
    delivery: &'a mut DispatchDelivery<Abi>,
    matching: &'a MatchingRead,
    decl_watches: &'a DeclWatchesOf<Abi>,
    #[cfg(feature = "liveliness")]
    departed: &'a mut Departed,
}

impl<Abi: EngineCallbacks, F: FaceSets> ControlParts<'_, Abi, F> {
    /// Hand `with` the application's part, the delivery, the set of face `face` in the face table,
    /// what the observer's fan reads of the session's gets on that face (`FaceAsks`) and the sets
    /// of the faces beside it, looked up as `face_set` looks a set up: whether the face
    /// table holds the face, `with` not run where not.
    ///
    /// Written into its caller, as the lookup is written into it and `with` into the lookup
    /// (`FaceSets::split_with`): a frame between any two is one more call for every record dispatched.
    #[inline(always)]
    fn with_face(
        &mut self,
        face: HeldFace,
        written: bool,
        with: impl FnOnce(
            &mut App<Abi>,
            &mut DispatchDelivery<Abi>,
            &mut FaceRow,
            &mut FaceAsks,
            OtherFaces<'_>,
        ),
    ) -> bool {
        if written {
            self.matching.wrote();
        }
        #[cfg(all(test, feature = "std"))]
        {
            self.delivery.counts.face_lookups += 1;
        }
        let (faces, app, delivery) = (&mut *self.faces, &mut *self.app, &mut *self.delivery);
        faces.split_with(face, |set, others| {
            #[cfg(feature = "liveliness-get")]
            let mut asks = SnapshotAsks::default();
            #[cfg(not(feature = "liveliness-get"))]
            let mut asks = NoRequesters;
            with(app, delivery, set, &mut asks, others)
        })
    }

    /// What the declaration watches are told after a dispatch of face `face`: that its peer ended
    /// its initial declarations, when it had not before the dispatch (`was_final`) and has now,
    /// and that what they are told next is a group's until a link's frame says otherwise, so a
    /// group's members are never told as a link's peer. The face keeps the last watch declared before
    /// that end, for the watches whose catch-up is still to read it (`Told::synced_at`).
    #[inline(always)]
    fn tell_watches_after(
        &mut self,
        face: HeldFace,
        #[cfg(feature = "declarations-synced-event")] was_final: bool,
    ) {
        #[cfg(feature = "declarations-synced-event")]
        if !was_final && declarations_final(&*self.faces, face) {
            if let Some(number) = self.decl_watches.heard_synced() {
                self.faces.keep_synced(face, number);
            }
        }
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        // SAFETY: the dispatch holds the session's state, which its lock guards.
        unsafe {
            self.decl_watches.heard_all();
        }
        // Read only where the build has watches, and `face` only with the synced event.
        let _ = (self.decl_watches, face);
    }

    /// A Declare of face `face` lent where its frame lies, of anything but a key
    /// (`Self::dispatch_key_declare`), which the one dispatch's Declare arm hands here, under one
    /// lookup of the face: its peer token lent into `token` (`lend_token`), the room a token's record
    /// alone is handed with, one a pending liveliness get claims going to that get alone, then the
    /// declaration to the declaration planes against that face's tables
    /// (`SlotObserverOf::dispatch_declare_record`), and to the face's legs and the snapshots' rows.
    /// A face the face table no longer holds hears nothing and lends no token. Whether the record
    /// moved what the hold's end reads, a get's leg among it, and whether the face's rows refused
    /// the declaration.
    #[cfg(feature = "declare")]
    pub(super) fn dispatch_declare_record(
        &mut self,
        face: HeldFace,
        declare: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>,
        #[cfg(feature = "liveliness")] token: Option<&mut TokenRoom>,
    ) -> wz_session_core::declare::remote::DeclareCame {
        use wz_session_core::declare::remote::DeclareCame;
        #[cfg(feature = "declarations-synced-event")]
        let was_final = declarations_final(&*self.faces, face);
        // The faces' tables are marked written only where the record moved what the write filters
        // read of them: a peer's declaration on a key no filter meets moves no verdict and no
        // listener, so the let-go after it publishes nothing again (`MatchingRead::written`).
        let mut came = DeclareCame::NOTHING;
        let ended = wz_session_core::declare::remote::ended_interest(declare.view());
        let taken = TakenAhead {
            // The one write counted below, where the record moved what the filters read. A router
            // answers the filters in the faces' stead once it speaks for the session.
            written: match () {
                #[cfg(not(feature = "router"))]
                () => core::num::NonZeroU64::new(self.matching.written().wrapping_add(1)),
                #[cfg(feature = "router")]
                () => None,
            },
            ..READ_TAKES
        };
        self.with_face(face, false, |app, delivery, set, asks, others| {
            if wz_session_core::sn::LOST_DECLARATIONS_ARE_ASKED && declare.sender() == 0 {
                hear_answer(set, declare);
            }
            // The token is read under the lookup the planes are handed, so the Declare looks
            // its face up once.
            #[cfg(feature = "liveliness")]
            if let Some(token) = token {
                let read = lend_token(
                    app,
                    set,
                    #[cfg(feature = "liveliness-get")]
                    (face.at(), &mut *asks),
                    declare,
                    token,
                );
                // A token a pending liveliness get claims is that get's alone: no plane reads it.
                #[cfg(feature = "liveliness-get")]
                if matches!(token.lent, TokenLent::Token { .. }) {
                    return;
                }
                came = app.dispatch_taken_token(&mut set.peer, asks, declare);
                came = came | read;
                return;
            }
            // What the peer says in answer to an Interest of the session's is told apart from what it
            // says unasked: it goes with that Interest (`Self::let_go_answers`).
            let mut answers = Answers::Nothing;
            if let Some(interest) = answered_interest(declare) {
                core::hint::cold_path();
                answers = answer_of(app, set, declare, interest);
                if matches!(answers, Answers::EndedInterest) {
                    return;
                }
            }
            came = tell_planes(app, delivery, set, asks, declare, &others, taken);
            if let Answers::Interest(interest, kind, id) = answers {
                core::hint::cold_path();
                let link = super::link_sets::face_link(set);
                let aggregates = !set.tells_as_asked;
                (set.peer.remote_mut()).mark_answer(
                    kind,
                    id,
                    wz_session_core::thin_call::Consult::new(&|key: &str| {
                        (app.tables).asks_peers_for(Some(interest), kind, key, link, aggregates)
                    }),
                );
            } else if set.tells_as_asked && hold_as_asked(app, set, declare, &others) {
                came = came | DeclareCame::MOVED;
            }
            // The end of a face's answer to a write filter's Interest: from here on the filter holds
            // back what the face's peer did not declare. What the peers declared the filters stands,
            // but where the record itself moved it.
            if let Some(interest) = ended.filter(|_| declare.sender() == 0) {
                core::hint::cold_path();
                let interest = wz_session_core::wire_id::interest_id_as_read(interest);
                let written = taken.written.filter(|_| !came.moved());
                if app.tables.filter_answered(interest, face.at(), written) {
                    came = came | DeclareCame::MOVED;
                }
            }
        });
        if came.moved() {
            self.matching.wrote();
        }
        // A declaration's Final ends a snapshot's leg.
        #[cfg(feature = "liveliness-get")]
        if let Some(interest_id) = ended {
            core::hint::cold_path();
            let interest_id = wz_session_core::wire_id::interest_id_as_read(interest_id);
            self.end_snapshot_leg(
                face,
                #[cfg(feature = "group")]
                declare.sender(),
                interest_id,
            );
            // The last leg ends the get, which the hold's end hands out.
            came = came | DeclareCame::MOVED;
        }
        self.tell_watches_after(
            face,
            #[cfg(feature = "declarations-synced-event")]
            was_final,
        );
        came
    }

    /// A key's Declare of face `face` lent where its frame lies (`LentDeclare::of_key`), under one
    /// lookup of the face: bound to or taken out of its peer's aliases
    /// (`SlotObserverOf::dispatch_key_declare`). It is no token, ends no snapshot's leg and no
    /// peer's initial declarations, and no watch is told of one, so nothing of those is read. A
    /// face the face table no longer holds hears nothing. Whether the record moved what the hold's
    /// end reads, and whether the face's rows refused the key.
    #[cfg(feature = "declare")]
    pub(super) fn dispatch_key_declare(
        &mut self,
        face: HeldFace,
        declare: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>,
    ) -> wz_session_core::declare::remote::DeclareCame {
        #[cfg(all(test, feature = "std"))]
        {
            self.delivery.counts.face_lookups += 1;
        }
        let Some(set) = self.faces.set_mut(face) else {
            core::hint::cold_path();
            return wz_session_core::declare::remote::DeclareCame::NOTHING;
        };
        let came = self.app.dispatch_key_declare(&mut set.peer, declare);
        if wz_session_core::sn::LOST_DECLARATIONS_ARE_ASKED && declare.sender() == 0 {
            hear_number(set, declare, came.refused());
        }
        if came.moved() {
            self.matching.wrote();
        }
        came
    }

    /// The key face `face`'s peer declared by `declare`, a key's Declare its tables took
    /// (`Self::dispatch_key_declare`), handed to `hear` with its id: where that says how the peer's
    /// ids are read from here on, the tables read them so and are marked written. Whether it did.
    #[cfg(all(feature = "declare", feature = "shared-key-ids"))]
    pub(super) fn read_key_declared(
        &mut self,
        face: HeldFace,
        declare: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>,
        hear: &mut dyn FnMut(
            wz_session_core::wire_id::ExprId,
            &str,
        ) -> Option<wz_session_core::driver_loop::KeyTableReading>,
    ) -> bool {
        let Some(set) = self.faces.set_mut(face) else {
            return false;
        };
        let Some(reading) = set.peer.key_declared(declare, hear).flatten() else {
            return false;
        };
        self.read_ids_by(face, reading);
        true
    }

    /// Whether the numbers the peer of face `face` declared no key by are read in what it declares alone,
    /// until one shows whether the peer holds the session's dictionary (`Session::shows_list`).
    #[cfg(all(feature = "declare", feature = "shared-key-ids"))]
    pub(super) fn awaits_number(&mut self, face: HeldFace) -> bool {
        self.faces
            .set_mut(face)
            .is_some_and(|set| set.peer.awaits_number())
    }

    /// The records of face `face` after this one are read by `reading`.
    #[cfg(feature = "shared-key-ids")]
    #[cold]
    pub(super) fn read_ids_by(
        &mut self,
        face: HeldFace,
        reading: wz_session_core::driver_loop::KeyTableReading,
    ) {
        if let Some(set) = self.faces.set_mut(face) {
            set.follow_link(IterationEvent::KeyTable(reading));
            self.matching.wrote();
        }
    }

    /// What a face's legs and the gets' rows take of `record`, a reply lent where its frame lies: a
    /// ResponseFinal ends its leg at the last its face owes, and then that leg of its get's row, as
    /// a DeclFinal ends a snapshot's (`Self::dispatch_declare_record`). Whether a column's get is left
    /// to other faces by it ([`leaves_columns`]).
    #[cfg(feature = "query")]
    fn take_lent_answer(
        &mut self,
        face: HeldFace,
        #[cfg(wz_group_senders)] sender: Option<wz_session_core::session_zid::SessionZid>,
        #[cfg(feature = "group")] names: wz_session_core::wire_id::RequestNames,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
    ) -> bool {
        record.response_final().is_some_and(|response_final| {
            self.end_get_leg(
                face,
                #[cfg(feature = "group")]
                record.sender(),
                #[cfg(wz_group_senders)]
                sender,
                #[cfg(feature = "group")]
                names.turned(response_final.request_id),
                #[cfg(not(feature = "group"))]
                response_final.request_id,
            )
        })
    }

    /// A Final of the get `rid` names came from face `face`: the leg the face owes it ends in the
    /// get's column, a group's member taking one from its group's count, the last leg ending the
    /// get answered, which the delivery after the hold hands out. A Final of a face the get does
    /// not hold owed is stray, and ends nothing. Read by the face's place alone, with no look at
    /// the face: a face that left holds no bit of any get (`SessionTables::lose_face_legs`). Whether a
    /// column's get is left to others by it, faces or members of the face's group
    /// ([`leaves_columns`]).
    #[cfg(feature = "query")]
    fn end_get_leg(
        &mut self,
        face: HeldFace,
        #[cfg(feature = "group")] tag: u64,
        #[cfg(wz_group_senders)] sender: Option<wz_session_core::session_zid::SessionZid>,
        rid: wz_session_core::wire_id::RequestId,
    ) -> bool {
        wz_session_core::session_tables::get_of_request(rid).is_some_and(|get| {
            #[cfg(feature = "group")]
            if !self.member_said(get, face, tag) {
                return false;
            }
            // A get already ended or retired has no leg left to end: nothing to say. A get that
            // takes one member's answers alone is ended by that member's Final alone.
            #[cfg(wz_group_senders)]
            let left = self.app.tables.answer_leg_from(
                get,
                face.at(),
                sender.as_ref().map(SessionZid::as_slice),
            );
            #[cfg(not(wz_group_senders))]
            let left = self.app.tables.answer_leg(get, face.at());
            leaves_columns(&self.app.tables, get, left)
        })
    }

    /// The DeclFinal of the snapshot `interest_id` names on face `face` came: its leg there ends,
    /// as a query's leg ends at its Final ([`Self::end_get_leg`]). An id of the snapshots' range
    /// whose snapshot is no longer pending is a late answer: dropped.
    #[cfg(feature = "liveliness-get")]
    fn end_snapshot_leg(
        &mut self,
        face: HeldFace,
        #[cfg(feature = "group")] tag: u64,
        interest_id: wz_session_core::wire_id::InterestId,
    ) {
        // An Interest of another kind (a subscriber's, a filter's) is no snapshot's.
        if let Some(get) = self.app.tables.snapshot_get(interest_id) {
            #[cfg(feature = "group")]
            if !self.member_said(get, face, tag) {
                return;
            }
            // A Final of a face the snapshot was not asked of is stray: nothing to say.
            let _ = self.app.tables.answer_leg(get, face.at());
        }
    }

    /// The member of the group at `face` tagged `tag`, 0 for a link's peer, said its Final of the get
    /// `handle` names: its node owes no other, at whichever of its addresses. Whether it owed one at any
    /// of them, or may have, so that the Final ends a leg (`SessionTables::end_member`): a link's peer
    /// is asked no more than its leg says.
    #[cfg(all(feature = "group", feature = "query"))]
    #[inline]
    fn member_said(&mut self, handle: PendingGetHandle, face: HeldFace, tag: u64) -> bool {
        if tag == 0 {
            return true;
        }
        let at = face.at();
        let (mut said, mut after, mut owed) = (tag, None, false);
        loop {
            owed |= self.app.tables.end_member(handle, at, said);
            let Some(other) = self.faces.tag_beside(at, tag, after) else {
                return owed;
            };
            (said, after) = (other, Some(other));
        }
    }

    /// What a lost link of face `id` takes with it: what its peer declared, the legs of the gets
    /// asked of it, each ended on its get's row (`SessionTables::lose_face_legs`) as its peer can
    /// send no Final now, the last leg of a get ending it answered, which the delivery after the
    /// hold hands out; and its peer's tokens, retracted as the session hands each out
    /// (`Session::hand_lost_tokens`), the rest owed.
    /// The face's tables keep their rows for the link that comes up next. One body for every engine
    /// that holds the state: no part of it names the engine's links or clock.
    #[inline(never)]
    pub(super) fn lose_face(&mut self, id: FaceId) {
        self.flush_declarations_on_link_loss(id);
        // The next link's peer has told nothing of what the write filters ask.
        self.app.tables.forget_answers(self.faces.held(id).at());
        // The Interests its peer kept went with its session, as its declarations did.
        #[cfg(feature = "interest-answer")]
        {
            let face = self.faces.held(id);
            if let Some(set) = self.faces.set_mut(face) {
                set.peer.subscribers_mut().forget_interests();
            }
        }
        // The place of a face the table does not hold is past every column's, so it ends no leg.
        #[cfg(feature = "query")]
        self.app.tables.lose_face_legs(self.faces.held(id).at());
        #[cfg(feature = "liveliness")]
        self.departed.lose_tokens(&mut *self.faces, id);
    }

    /// The link of face `id` was lost: every subscriber and queryable its peer declared is gone,
    /// and the matching listeners are told what that makes of them, the other faces' peers
    /// counting as they do.
    fn flush_declarations_on_link_loss(&mut self, id: FaceId) {
        let face = self.faces.held(id);
        self.with_face(face, true, |app, _, set, _, others| {
            app.flush_declarations_on_link_loss_among(&mut set.peer, &others);
            // The next link's drops are told from its first.
            set.dropped = Default::default();
            // The next link's peer says all it declares unasked, and the tokens this one left are
            // let go of whole.
            set.reask = Default::default();
        });
    }

    /// The peer of face `face` answered an ask for all it declares whole: each subscriber and
    /// queryable it did not say again is taken as undeclared, and the matching listeners are told
    /// what that makes of them (`SlotObserverOf::let_go_unheard_among`).
    #[cold]
    #[inline(never)]
    pub(super) fn let_go_unheard(&mut self, face: HeldFace) {
        self.with_face(face, true, |app, _, set, _, others| {
            app.let_go_unheard_among(&mut set.peer, &others);
        });
    }

    /// An Interest of a write filter's ended: each subscriber and queryable the peer of face `face`
    /// said in answer to one alone that none left asks for is taken as undeclared, and the matching
    /// listeners are told what that makes of them (`SlotObserverOf::let_go_answers_among`). The
    /// faces' tables are marked written only where something went.
    #[cfg(feature = "declare")]
    #[cold]
    #[inline(never)]
    pub(super) fn let_go_answers(&mut self, face: HeldFace) {
        let mut went = false;
        self.with_face(face, false, |app, _, set, _, others| {
            went = app.let_go_answers_among(&mut set.peer, &others, !set.tells_as_asked);
        });
        if went {
            self.matching.wrote();
        }
        self.tell_watches_after(
            face,
            // The end of an Interest is no end of the peer's declarations.
            #[cfg(feature = "declarations-synced-event")]
            true,
        );
    }
}

/// What a peer's declaration of a subscriber or a queryable answers ([`answer_of`]).
#[cfg(feature = "declare")]
enum Answers {
    /// Nothing the session asks for by a write filter's Interest, or an entity the peer said unasked
    /// too: it stands until the peer's own retraction, but of a peer that tells as it is asked
    /// ([`hold_as_asked`]).
    Nothing,
    /// The Interest of a write filter, with entity `.2` of kind `.1`.
    Interest(
        wz_session_core::wire_id::InterestId,
        wz_session_core::declare::remote::DeclKind,
        u64,
    ),
    /// An Interest that ended before the answer came.
    EndedInterest,
}

/// The Interest of the session's own a link's peer says `record` in answer to: none for what it says
/// unasked, its initial declarations among it.
#[cfg(feature = "declare")]
#[inline(always)]
fn answered_interest(record: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>) -> Option<u64> {
    let named = record.view().interest_id.as_option().copied()?;
    (named != wz_session_core::extbound::INITIAL_INTEREST_ID && record.sender() == 0)
        .then_some(named)
}

/// What the declaration `record` of the peer of the face `set` is of, said in answer to `interest`,
/// answers. An answer to an Interest that ended is one the peer let go of as it read that end, as
/// zenoh's does what it answered before it, and retracts no more. One that answers an ask for all the
/// peer declares (`wz_session_core::reask`) says again what it said unasked, and a build that routes
/// asks by the router's ids, so neither is told of here; nor is an entity declared under `0`, whose
/// row is held under an id of the rows' own.
#[cfg(feature = "declare")]
#[cold]
#[inline(never)]
fn answer_of<Abi: EngineCallbacks>(
    app: &App<Abi>,
    set: &mut FaceRow,
    record: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>,
    interest: u64,
) -> Answers {
    use wz_session_core::declare::remote::{declared_id, DeclKind};
    let declare = record.view();
    let kind = DeclKind::named_by(&declare.body).filter(|&kind| kind != DeclKind::Token);
    let (Some(kind), Some(id)) = (kind, declared_id(declare).filter(|&id| id != 0)) else {
        return Answers::Nothing;
    };
    if set.reask.iter().any(|reask| reask.names(Some(interest))) {
        return Answers::Nothing;
    }
    let interest = wz_session_core::wire_id::interest_id_as_read(interest);
    if !app.tables.asks_under(interest) {
        return if cfg!(feature = "router") {
            Answers::Nothing
        } else {
            Answers::EndedInterest
        };
    }
    if set.peer.remote_mut().holds_unasked(kind, id) {
        return Answers::Nothing;
    }
    Answers::Interest(interest, kind, id)
}

/// Hand `declare`, of the peer of the face `set` is of, to the declaration planes
/// (`SlotObserverOf::dispatch_declare_record`). A body of its own: written into the one place that
/// calls it, the compiler lays it out once for a declaration that answers an Interest and once more for
/// one that does not.
#[cfg(feature = "declare")]
#[inline(never)]
fn tell_planes<Abi: EngineCallbacks>(
    app: &mut App<Abi>,
    delivery: &mut DispatchDelivery<Abi>,
    set: &mut FaceRow,
    asks: &mut FaceAsks,
    declare: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>,
    others: &OtherFaces<'_>,
    taken: TakenAhead,
) -> wz_session_core::declare::remote::DeclareCame {
    app.dispatch_declare_record(delivery, &mut set.peer, asks, declare, others, taken)
}

/// What the peer of the face `set` is of, one that tells a declaration only where an Interest of the
/// session's asks for it (`FaceRow::tells_as_asked`), said by `record`: a subscriber or a queryable
/// it names no Interest with stands with the write filters that ask for it, as an answer to one does.
/// One that none asks for came past the end of its Interest, which the peer read after it said this
/// and let go of it by, so it goes at once; a build that routes asks by the router's ids too, which
/// are not told of here. Whether anything went.
#[cfg(feature = "declare")]
#[cold]
#[inline(never)]
fn hold_as_asked<Abi: EngineCallbacks>(
    app: &mut App<Abi>,
    set: &mut FaceRow,
    record: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>,
    others: &OtherFaces<'_>,
) -> bool {
    use wz_session_core::declare::remote::{declared_id, DeclKind};
    let declare = record.view();
    let kind = DeclKind::named_by(&declare.body).filter(|&kind| kind != DeclKind::Token);
    let Some((kind, id)) = kind.zip(declared_id(declare).filter(|&id| id != 0)) else {
        return false;
    };
    let link = super::link_sets::face_link(set);
    let unasked = core::cell::Cell::new(false);
    let asks = |key: &str| {
        unasked.set(!app.tables.asks_peers_for(None, kind, key, link, false));
        true
    };
    (set.peer.remote_mut()).mark_answer(kind, id, wz_session_core::thin_call::Consult::new(&asks));
    !cfg!(feature = "router")
        && unasked.get()
        && app.let_go_answers_among(&mut set.peer, others, false)
}

/// Tell the ask of the face `set` is of, where one is under way, that its peer declared `record`: one
/// that names the ask is of its answer. An answer under no id of its own clears no mark of what the
/// peer declared, so the marks go and what it declared stays read as it was.
#[cfg(feature = "declare")]
#[inline(always)]
fn hear_answer(set: &mut FaceRow, record: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>) {
    let declare = record.view();
    let named = declare.interest_id.as_option().copied();
    let Some(reask) = set.reask.first_mut().filter(|reask| reask.names(named)) else {
        return;
    };
    core::hint::cold_path();
    let ends = wz_session_core::declare::remote::ended_interest(declare).is_some();
    let unnumbered = wz_session_core::declare::remote::declared_id(declare) == Some(0);
    if reask.hears(named, ends, unnumbered) {
        set.peer
            .remote_mut()
            .mark_unheard(wz_session_core::declare::remote::AsksKey::new(
                &mut |_, _| false,
            ));
    }
}

/// Tell the ask of the face `set` is of, where one for the key of a number is under way, what the
/// peer's Declare of a key `record` says of that number: its key, or that it stands for none.
/// `refused` where the face's rows had no room for it.
#[cfg(feature = "declare")]
#[inline(always)]
fn hear_number(
    set: &mut FaceRow,
    record: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>,
    refused: bool,
) {
    use wz_session_core::reask::{Reask, Said};
    let Some(reask) = set
        .reask
        .first_mut()
        .filter(|reask| Reask::asks_a_number(reask))
    else {
        return;
    };
    core::hint::cold_path();
    if let Some((number, declares)) = record.numbered_key() {
        let said = match (declares, refused) {
            (false, _) => Said::None,
            (true, true) => Said::Refused,
            (true, false) => Said::Key,
        };
        let _ = reask.said(number, said);
    }
}

/// The peer token of the Declare `record` lends, read over the frame and `set`, the set of the
/// face at place `at`, under the one lookup of the face its Declare's entry made
/// (`ControlParts::dispatch_declare_record`). It marks no write of the face's tables
/// (`MatchingRead::written`): most Declares carry no token, and the entry marks what the planes
/// moved. An alive token answering a pending liveliness get is that get's, its key written into the
/// key of `room`'s news (`TokenLent::Token`), and any other token bound or unbound is news for the
/// liveliness subscribers, written into `room`'s news (`TokenLent::News`). Nothing for a token
/// whose interest a pending get names. What it read is written in `room`; its answer is what the
/// token's Declare came to beside that, none of it moved. Called with a token's record alone.
// Out of line: written into the entry, its places would stand on the stack of every declaration.
#[cfg(feature = "liveliness")]
#[inline(never)]
fn lend_token<Abi: EngineCallbacks>(
    app: &mut App<Abi>,
    set: &mut FaceRow,
    #[cfg(feature = "liveliness-get")] (at, asks): (usize, &mut SnapshotAsks),
    record: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>,
    room: &mut TokenRoom,
) -> wz_session_core::declare::remote::DeclareCame {
    use wz_session_core::wireexpr_resolve::ComposeRoom;
    let declare = record.view();
    let named = declare.interest_id.as_option().copied();
    // A key the frame does not hold whole is composed in the session's room, no key of this chain.
    let mut frame = Default::default();
    let composed = app.room.buffer(&mut frame);
    #[cfg(feature = "advanced")]
    let link = super::link_sets::face_link(set);
    // The aliases are read and the tokens written in one lend of the peer's tables.
    let wz_session_core::peer_tables::PeerTablesMut {
        subscribers,
        remote,
        ..
    } = set.peer.views_mut();
    let mut tokens = remote.into_tokens();
    let spaces = subscribers
        .into_shared()
        .mapping_spaces_of(record, &app.tables)
        .from_sender(record.sender());
    // An alive token answering a pending liveliness get is that get's alone; any other whose
    // interest a pending get names is left to the get's legs. The get is looked up once, a snapshot
    // being the face's while its column holds the face's place.
    #[cfg(feature = "liveliness-get")]
    if let Some((interest_id, get)) = named.and_then(|id| {
        // A token the peer declares names no interest; one an Interest or a get asked for does.
        core::hint::cold_path();
        let own = wz_session_core::wire_id::interest_id_as_read(id);
        Some((own, snapshot_asked_of(&app.tables, own, at)?))
    }) {
        // The engine reads no count of keys past the room; the claim needs one to write to.
        let mut oversize = 0;
        // Its node's own id of it, under the tag its table would hold it by, as any token's.
        let token = record.alive_token();
        let claimed = wz_session_core::declare::liveliness_get::claim_answering_token_view(
            declare,
            |_| true,
            spaces,
            composed,
            room.news.key_room(token.unwrap_or(0)).into(),
            &mut oversize,
        );
        if claimed.is_some() {
            room.lent = TokenLent::Token { interest_id, get };
            return wz_session_core::declare::remote::DeclareCame::NOTHING;
        }
        if token
            .is_some_and(|token| tokens.hold_answer(&declare.body, spaces, token, &mut room.news))
        {
            room.lent = TokenLent::Token { interest_id, get };
            return wz_session_core::declare::remote::DeclareCame::NOTHING;
        }
        // An alive token whose key cannot be read is an answer lost.
        asks.claimed = named;
        if token.is_some() {
            super::tables_mut(app).lose_reply(get, GetKind::Snapshot, at, None);
            // The caller asks the peer of a link for the key of the number, if that is why.
            if record.sender() == 0 {
                return wz_session_core::declare::remote::DeclareCame::UNKNOWN_NUMBER;
            }
        }
        return wz_session_core::declare::remote::DeclareCame::NOTHING;
    }
    // A peer's declarations of the initial interest are news to every row, as a live one is.
    let historical = wz_session_core::extbound::answers_current_interest(named);
    // Those of the initial interest stood before the link did, as those of one asked again did.
    room.news.answering(named.is_some());
    // What the link may have lost is news as it is said again, whatever asked for it.
    let historical = historical && !set.reask.iter().any(|reask| reask.names(named));
    #[cfg(feature = "group")]
    let historical = historical && !room.owed;
    // An Interest for what is alive now is answered under the id `0`, and what is alive then is told
    // of no more (`zenoh/src/net/routing/hat/broker/interests.rs` @ `TokenId::default()`): one
    // that comes past its snapshot's end is no token that stands.
    if historical && wz_session_core::declare::remote::declared_id(declare) == Some(0) {
        core::hint::cold_path();
        return wz_session_core::declare::remote::DeclareCame::NOTHING;
    }
    #[cfg(feature = "advanced")]
    let mut composed = composed;
    let came = tokens.take_token_view(
        &declare.body,
        spaces,
        historical,
        #[cfg(feature = "advanced")]
        composed.lent(),
        #[cfg(not(feature = "advanced"))]
        composed,
        &mut room.news,
    );
    #[cfg(feature = "advanced")]
    let missed = came.refused()
        && room
            .news
            .hold_refused(&declare.body, spaces, historical, link, composed);
    let told = came.moved();
    #[cfg(feature = "advanced")]
    let told = told || missed;
    if told {
        room.lent = TokenLent::News {
            #[cfg(feature = "advanced")]
            missed,
        };
    }
    came.unmoved()
}

/// The node each face's peer is, as the face's link said when it came up: what the faces of a
/// write filter addressed to one node are read by ([`Peers::declares_at`]).
#[cfg(feature = "publish-target")]
pub(super) trait FaceNodes {
    /// Whether the peer of the face at place `at` is the node `node` names, as
    /// [`wz_session_core::peer_target::names_node`] compares them: `false` for a place that holds
    /// no face, and for a face whose peer said nothing of itself. Asked of each face a walk of the
    /// table is at, so by the place, which is no search of the table.
    fn names(&self, at: usize, node: &[u8]) -> bool;
}

/// The one question of [`FaceNodes`], as a table of faces that has nodes answers it.
#[cfg(feature = "publish-target")]
type NamesNode<F> = fn(&F, usize, &[u8]) -> bool;

/// What a write filter's verdict and a matching listener's are read off: every face's peer's
/// declarations, as the face table holds them, each search of them counted for the tests
/// (`DispatchCounts::peer_looks`).
pub(super) struct Peers<'a, F> {
    /// The count of the faces' writes the verdicts read off them hold at.
    matching: &'a MatchingRead,
    faces: &'a F,
    /// Which node each face's peer is, where the engine reads it ([`FaceNodes::names`],
    /// [`Self::naming`]); `None` answers no face as any node's.
    #[cfg(feature = "publish-target")]
    names: Option<NamesNode<F>>,
    /// What the router answered in the faces' stead, once it speaks for the session
    /// ([`Self::routed`]).
    #[cfg(feature = "router")]
    routed: Option<&'a super::router_role::RoutedMatches>,
    /// Whether a listener on a key counts a peer's queryable only where its key includes the
    /// listener's ([`Self::including`]); an entity's write filter never reads it.
    #[cfg(feature = "key-matching-listener")]
    includes: bool,
    /// How a write filter that asked for an aggregated answer counts a peer's declaration
    /// ([`Self::aggregating`]): held in no byte where the build fixes the policy, whose one value
    /// then decides [`PeerDeclarations::declares_asked`] when the build is compiled.
    aggregate: Bound<AggregateFilterMatch, { <AggregateFilterMatch as PolicyValue>::HELD }>,
    /// Where the tests count each search.
    #[cfg(test)]
    looks: &'a core::cell::Cell<usize>,
}

impl<'a, Rec: RowParts> Peers<'a, FaceTable<Rec>> {
    /// What the peers of the faces the session's state `state` holds declared, read at its count of
    /// the faces' writes.
    pub(super) fn of<Abi: EngineCallbacks, Eng, Held>(
        state: &'a super::SessionState<Rec, Abi, Eng, Held>,
    ) -> Self {
        Self {
            matching: &state.matching,
            faces: &state.faces,
            #[cfg(feature = "publish-target")]
            names: None,
            #[cfg(feature = "router")]
            routed: None,
            #[cfg(feature = "key-matching-listener")]
            includes: false,
            aggregate: Bound::default(),
            #[cfg(test)]
            looks: &state.delivery.counts.peer_looks,
        }
    }
}

impl<'a, F: FaceSets> Peers<'a, F> {
    /// These peers, a write filter that asked them for an aggregated answer counting their
    /// declarations as the session's `aggregate-filter-match` policy says: with `Equals`, of a
    /// peer that ended its answer to the filter's Interest only one on the filter's own key, which is
    /// the key a router's aggregated answer names, as zenoh-pico hands a declaration to an aggregate
    /// Interest (`vendor/zenoh-pico/src/session/interest.c` @
    /// `? _z_keyexpr_equals(&_Z_RC_IN_VAL(intr)->_key, key)`), and of a peer that has not, or answers
    /// none, every one whose key meets the filter's, as what it declared was aggregated for no
    /// filter or for another; with `Intersects` every one whose key meets the filter's, as every other filter counts them.
    pub(super) fn aggregating(self, rule: AggregateFilterMatch) -> Self {
        // The session's value is inside the build's domain, which its policy was selected in.
        match Bound::select(rule) {
            Ok(aggregate) => Self { aggregate, ..self },
            Err(_) => self,
        }
    }

    /// These peers, a matching status of a querier counting each one's queryables as the
    /// session's `querier-matching-includes` policy says: with `includes` only a queryable whose
    /// key includes the querier's, as zenoh's tables count them
    /// (`zenoh/src/net/routing/hat/broker/queries.rs` @ `ke.includes(key_expr)`), and without it
    /// every queryable a get on the key is sent to, as zenoh-pico's filter does.
    #[cfg(feature = "key-matching-listener")]
    pub(super) fn including(self, includes: bool) -> Self {
        Self { includes, ..self }
    }

    /// These peers as the router answers for them (`router_role::RoutedMatches`): the faces' peers
    /// declare to the router once it speaks for the session, and the router answers for the other
    /// nodes together and for each one node a filter is addressed to.
    #[cfg(feature = "router")]
    pub(super) fn routed(self, routed: &'a super::router_role::RoutedMatches) -> Self {
        Self {
            routed: Some(routed),
            ..self
        }
    }

    /// These peers, each face's node read off the faces' table, so a write filter addressed to one node
    /// counts that node's face alone.
    #[cfg(feature = "publish-target")]
    pub(super) fn naming(self) -> Self
    where
        F: FaceNodes,
    {
        Self {
            names: Some(F::names),
            ..self
        }
    }

    /// [`PeerDeclarations::declares`] with each face's declarations read by `rule`, and by equality
    /// at the places `equals` names: the one body
    /// both an ordinary filter and an aggregated one are read by. The router's own tables answer
    /// once it speaks for the session, by its rule for any filter.
    // In line at both of its callers, as each reader of a verdict holds the verdict in line: the
    // read is a call of the face table's one walk (`FaceSets::any_declares`), not a body of its
    // own between them.
    #[inline(always)]
    fn declares_by(&self, plane: Plane, key: &str, rule: KeyRule, equals: FaceMarks) -> bool {
        #[cfg(test)]
        self.looks.set(self.looks.get() + 1);
        #[cfg(feature = "router")]
        if let Some(routed) = self.routed {
            return routed.declares(plane, key);
        }
        self.faces.any_declares(plane, key, rule, equals)
    }
}

impl<F: FaceSets> PeerDeclarations for Peers<'_, F> {
    fn declares(&self, plane: Plane, key: &str) -> bool {
        self.declares_by(plane, key, KeyRule::Meets, FaceMarks::NONE)
    }

    fn declares_at(&self, plane: Plane, key: &str, node: &[u8]) -> bool {
        #[cfg(test)]
        self.looks.set(self.looks.get() + 1);
        // Once the router speaks for the session it answers for the one node too.
        #[cfg(all(feature = "router", feature = "publish-target"))]
        if let Some(routed) = self.routed {
            return routed.declares_at(plane, key, node);
        }
        #[cfg(all(feature = "router", not(feature = "publish-target")))]
        if self.routed.is_some() {
            return false;
        }
        #[cfg(feature = "publish-target")]
        if let Some(names) = self.names {
            let mut declared = false;
            self.faces.each(OnFace::new(&mut |at, face| {
                declared = declared
                    || (names(self.faces, at, node)
                        && face_declares(face, plane, key, KeyRule::Meets));
            }));
            return declared;
        }
        // No face is any node's where the engine reads no node.
        let _ = (plane, key, node);
        false
    }

    fn untold(
        &self,
        told_all: ToldAll,
        links: wz_session_core::link_restriction::RowLinks,
        node: Option<&[u8]>,
    ) -> bool {
        // The router's own tables hold all it was told, and it answers once it speaks for the session.
        #[cfg(feature = "router")]
        if self.routed.is_some() {
            return false;
        }
        self.faces.any_untold(links, told_all, |at| match node {
            None => true,
            #[cfg(feature = "publish-target")]
            Some(node) => self.names.is_some_and(|names| names(self.faces, at, node)),
            // No face is any node's where the engine reads no node.
            #[cfg(not(feature = "publish-target"))]
            Some(_) => {
                let _ = at;
                false
            }
        })
    }

    #[cfg(feature = "link-write-filter")]
    fn unfiltered(
        &self,
        links: wz_session_core::link_restriction::RowLinks,
        node: Option<&[u8]>,
    ) -> bool {
        #[cfg(feature = "router")]
        if self.routed.is_some() {
            return false;
        }
        self.faces.any_unfiltered(links, |at| match node {
            None => true,
            #[cfg(feature = "publish-target")]
            Some(node) => self.names.is_some_and(|names| names(self.faces, at, node)),
            #[cfg(not(feature = "publish-target"))]
            Some(_) => {
                let _ = at;
                false
            }
        })
    }

    fn declares_asked(&self, plane: Plane, key: &str, aggregated: Option<FaceMarks>) -> bool {
        let equals = match (aggregated, self.aggregate.get()) {
            (Some(answered), AggregateFilterMatch::Equals) => answered,
            _ => FaceMarks::NONE,
        };
        self.declares_by(plane, key, KeyRule::Meets, equals)
    }

    #[cfg(feature = "key-matching-listener")]
    fn matching_declares(&self, plane: Plane, key: &str) -> bool {
        // The router's own tables answer once it speaks for the session, by the same policy.
        #[cfg(feature = "router")]
        if let Some(routed) = self.routed {
            #[cfg(test)]
            self.looks.set(self.looks.get() + 1);
            return routed.matches(plane, key);
        }
        // The subscribers are counted one way under either value.
        let (true, Plane::Queryables { complete_required }) = (self.includes, plane) else {
            return self.declares(plane, key);
        };
        #[cfg(test)]
        self.looks.set(self.looks.get() + 1);
        let mut declared = false;
        self.faces.each(OnFace::new(&mut |_, face| {
            declared = declared || face_includes(face, key, complete_required);
        }));
        declared
    }

    fn written(&self) -> u64 {
        self.matching.written()
    }
}

/// The rule the declarations of the peer at place `at` are read by: equality where `equals` names the
/// place, and `rule` elsewhere.
fn rule_at(at: usize, rule: KeyRule, equals: FaceMarks) -> KeyRule {
    if equals.has(at) {
        KeyRule::Equals
    } else {
        rule
    }
}

/// Whether the peer of the face at place `at`, whose row is `face`, told all it holds, as `told_all`
/// tells it: what makes a match it did not declare one it does not have. A peer that ended its
/// initial declarations told all it held and tells each later one as it makes it, so a filter that
/// asked it an Interest waits for no answer of it: zenoh-pico's unicast peer sends none. A peer
/// whose link may lose a declaration unseen never told all: one it made since is not known of, so it
/// is sent what it may have declared.
pub(super) fn face_told_all(face: &FaceRow, at: usize, told_all: ToldAll) -> bool {
    let answered = match told_all {
        ToldAll::Answered(faces) => faces.has(at),
        ToldAll::Initial => false,
    };
    !face.loses_unseen && (answered || face.peer.remote_subscribers().initial_declarations_final())
}

/// Whether the peer of the face whose row is `face` declared a queryable whose key includes
/// `keyexpr`, a complete one where `complete_required`: what a querier's matching status counts
/// under `querier-matching-includes` ([`Peers::including`]).
#[cfg(feature = "key-matching-listener")]
fn face_includes(face: &FaceRow, keyexpr: &str, complete_required: bool) -> bool {
    #[cfg(any(feature = "query", feature = "queryable"))]
    {
        face.peer.remote_queryables().has_matching_at(
            keyexpr,
            wz_session_core::locality::Locality::Remote,
            complete_required,
            true,
        )
    }
    // A build without a querier or a queryable holds no queryable a peer declared.
    #[cfg(not(any(feature = "query", feature = "queryable")))]
    {
        let _ = (face, keyexpr, complete_required);
        false
    }
}

#[cfg(all(test, feature = "std"))]
std::thread_local! {
    /// How many times this thread asked a face whether its peer declared a key ([`face_declares`]).
    pub(crate) static FACES_ASKED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// Whether the peer of the face whose row is `face` declared what `plane` counts on `keyexpr`,
/// its key read as `rule` says, as [`FaceSets::any_declares`] asks each face.
fn face_declares(face: &FaceRow, plane: Plane, keyexpr: &str, rule: KeyRule) -> bool {
    #[cfg(all(test, feature = "std"))]
    FACES_ASKED.set(FACES_ASKED.get() + 1);
    match plane {
        Plane::Subscribers => face.peer.remote_subscribers().has_by(keyexpr, rule),
        #[cfg(any(feature = "query", feature = "queryable"))]
        Plane::Queryables { complete_required } => {
            face.peer
                .remote_queryables()
                .answers_query_by(keyexpr, complete_required, rule)
        }
        // A build without a querier or a queryable holds no queryable a peer declared.
        #[cfg(not(any(feature = "query", feature = "queryable")))]
        Plane::Queryables { .. } => false,
    }
}

/// Whether the peer of the face whose row is `face` declared a subscriber or a queryable whose key
/// meets `key` or one beneath it: what a key told for a peer's match is told the face for
/// (`SessionTables::tells_by_match`).
#[cfg(not(wz_told_at_once))]
pub(super) fn face_reaches(face: &FaceRow, key: &str) -> bool {
    let queryables = Plane::Queryables {
        complete_required: false,
    };
    [Plane::Subscribers, queryables]
        .into_iter()
        .any(|plane| face_declares(face, plane, key, KeyRule::Beneath))
}

/// Whether `links` admits the face whose row is `face` and its peer holds a token, as
/// [`FaceSets::any_tokens`] asks each face.
#[cfg(feature = "liveliness")]
fn face_holds_tokens(face: &FaceRow, links: wz_session_core::link_restriction::RowLinks) -> bool {
    links.admits(super::link_sets::face_link(face)) && face.peer.tokens().count() > 0
}

/// What the read takes of a face's records itself, ahead of the face's dispatch: every query of
/// the face (`queries`), with queryables its Final owed in the query's row of the plane and
/// handed to the queryables by the read, and without them dropped unread, so no plane stages a
/// reply or a Final the engine would have to drain; and, with liveliness, every peer token,
/// handed to the liveliness subscribers by the read (`tokens`).
#[cfg(feature = "declare")]
const READ_TAKES: TakenAhead = TakenAhead {
    queries: true,
    tokens: cfg!(feature = "liveliness"),
    declares: false,
    written: None,
};

/// What the tests count of the dispatches of the faces' records and of the searches of what the
/// peers declared: held by the session's delivery (`DispatchDelivery::counts`), which every dispatch
/// borrows, so each is counted where the work it counts is done.
#[cfg(test)]
#[derive(Default)]
pub(super) struct DispatchCounts {
    /// How often a face's tables were looked up to be handed out, written or not: what a test of
    /// the cost of one received sample counts.
    #[cfg(all(test, feature = "std"))]
    face_lookups: u64,
    /// How often what the peers declared was searched (`Peers`): what a test of the cost of a
    /// filtered put counts.
    peer_looks: core::cell::Cell<usize>,
    /// The lent Pushes handed to the subscribers' plane alone (`Dispatch::dispatch_push`, or
    /// `Dispatch::lend_push`), the face lookups their dispatches made with the drains after them,
    /// and the lent Pushes that reached the fan over every plane instead
    /// (`Dispatch::dispatch_record`): what a test of the cost of one received sample counts.
    #[cfg(all(test, feature = "std", feature = "push"))]
    pushes: (usize, usize, usize),
    /// The lent Responses and ResponseFinals handed to the pending gets alone
    /// (`Dispatch::dispatch_reply`): what a test of a reply's dispatch counts.
    #[cfg(all(test, feature = "std", feature = "query"))]
    replies_alone: usize,
    /// How often a run of Pushes was ended by a later record of its own frame
    /// (`Self::count_run_ended_within_frame`): what tells a test that a Push and the record after
    /// it came in one frame.
    #[cfg(all(test, feature = "std", feature = "queryable"))]
    runs_ended_within_frames: usize,
}

#[cfg(test)]
impl DispatchCounts {
    /// How often what the peers declared was searched.
    #[cfg(all(feature = "std", any(feature = "push", wz_face_spans)))]
    pub(super) fn peer_looks(&self) -> usize {
        self.peer_looks.get()
    }

    /// The lent Pushes handed to the subscribers' plane alone, the face lookups their dispatches
    /// and drains made, and the lent Pushes the fan over every plane was handed.
    #[cfg(all(feature = "push", feature = "std"))]
    pub(super) fn push_dispatches(&self) -> (usize, usize, usize) {
        self.pushes
    }

    /// The lent Responses and ResponseFinals handed to the pending gets alone.
    #[cfg(all(feature = "std", feature = "query"))]
    pub(super) fn reply_dispatches(&self) -> usize {
        self.replies_alone
    }

    /// One more run of Pushes ended by a later record of its own frame.
    #[cfg(all(feature = "std", feature = "queryable"))]
    pub(super) fn count_run_ended_within_frame(&mut self) {
        self.runs_ended_within_frames += 1;
    }

    /// How often a run of Pushes was ended by a later record of its own frame.
    #[cfg(all(feature = "std", feature = "push", feature = "queryable"))]
    pub(super) fn runs_ended_within_frames(&self) -> usize {
        self.runs_ended_within_frames
    }

    /// One more lent Push handed to the subscribers' plane alone, the face lookups since
    /// `looked` its own.
    #[cfg(all(feature = "push", feature = "std"))]
    pub(super) fn counted_push(&mut self, looked: u64) {
        let lookups = usize::try_from(self.face_lookups.wrapping_sub(looked)).unwrap_or(usize::MAX);
        self.pushes.0 += 1;
        self.pushes.1 += lookups;
    }

    /// How often a face's tables were looked up since the open: what a lent Push's count of its
    /// lookups starts from (`Self::counted_push`), and what a test of one record's lookups reads.
    #[cfg(all(
        feature = "std",
        any(
            feature = "push",
            all(test, feature = "queryable", feature = "liveliness-get")
        )
    ))]
    pub(super) fn lookups(&self) -> u64 {
        self.face_lookups
    }
}

/// What the read of a peer's Push finds for the walk of the subscribers after it: the delivery plan of
/// its key where the Push names a key its peer declared by its id alone
/// (`SessionTables::read_plan`), the class the face's peer is gated by and the link it is heard
/// through.
#[cfg(feature = "push")]
pub(super) type PushCame = (
    Option<wz_session_core::session_tables::Planned>,
    Option<wz_session_core::key_gate::ClassId>,
    wz_session_core::link_restriction::FaceLink,
);

/// What [`PushCame`] says before a Push is read.
#[cfg(feature = "push")]
pub(super) const NOTHING_CAME: PushCame = (
    None,
    None,
    wz_session_core::link_restriction::FaceLink::UNNAMED,
);

/// The set of face `face` in `faces`, looked up to be handed out, which the tests count
/// (`counts`). It marks no write of the face's peer tables (`MatchingRead::written`): a caller
/// that moves what the write filters read of them marks it where it does (`ControlParts`).
// The lifetime tells the tests' form, which lends `counts` too, whose lend is answered.
#[cfg_attr(not(all(test, feature = "std")), allow(clippy::needless_lifetimes))]
#[cfg(wz_face_set_lends)]
fn face_set<'f>(
    #[cfg(all(test, feature = "std"))] counts: &mut DispatchCounts,
    faces: &'f mut impl FaceSets,
    face: HeldFace,
) -> Option<&'f mut FaceRow> {
    #[cfg(all(test, feature = "std"))]
    {
        counts.face_lookups += 1;
    }
    faces.set_mut(face)
}

/// Whether an Interest of the peer of the face of `set` found no row since its link came up, as a
/// build whose log says so reads it; never in one that writes no log.
#[cfg(feature = "interest-answer")]
fn asked_past_rows(set: &mut FaceRow) -> bool {
    wz_session_core::dropped::DroppedLog::WRITES && set.peer.subscribers_mut().interests_past_rows()
}

impl Departed {
    /// Face `face` goes: its loss ended its legs on their gets' rows, so no get's column keeps its
    /// place (`SessionTables::lose_face_legs`); what its set holds is read by no walk of the faces
    /// from here, and goes with the face's record, which its caller drops or keeps with its place
    /// while it still owes its departure or its lost link's tokens. The dial role's face never goes. A group's face does not go either: a join its first step would end is
    /// refused before its face is made.
    #[cfg(any(feature = "listen", all(test, feature = "group", wz_face_spans)))]
    pub(super) fn remove_face(&mut self, matching: &MatchingRead, face: HeldFace) {
        if face.id == DIAL_FACE {
            return;
        }
        matching.wrote();
    }

    /// A group's face went with its group at the close, its tables with it: nothing they owed is
    /// owed any more. A unicast face's went with the loss of its link (`Self::lose_face`).
    #[cfg(feature = "group")]
    pub(super) fn group_ended(&mut self, matching: &MatchingRead) {
        matching.wrote();
    }
}

/// Whether the peer of face `face` has ended its initial declarations since its link came up.
#[cfg(feature = "declarations-synced-event")]
fn declarations_final(faces: &impl FaceSets, face: HeldFace) -> bool {
    faces
        .set(face)
        .is_some_and(|face| face.peer.remote_subscribers().initial_declarations_final())
}

impl<Rec: RowParts, Abi: EngineCallbacks, Eng, Held> Dispatch<'_, Rec, Abi, Eng, Held> {
    /// The next record's dispatch is of the link of `face`, whose peer's zid `peer` reads: what
    /// the watches are told of it is held as that peer's events (`DeclWatches::hear_link`). A
    /// group's dispatch says nothing, and what it tells is held for no one.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    pub(super) fn hear_decl_link(
        &self,
        face: HeldFace,
        peer: impl FnOnce() -> Option<wz_session_core::session_zid::SessionZid>,
    ) {
        // SAFETY: the dispatch holds the session's state, which its lock guards.
        unsafe { self.state.decl_watches.hear_link(face, peer) };
    }

    /// Write `stamp` into the tables of face `face` (`ShmStamp::stamp`); a face the face table
    /// no longer holds is stamped nothing.
    #[cfg(feature = "transport-shm")]
    pub(super) fn stamp_shm(&mut self, face: HeldFace, stamp: ShmStamp) {
        if let Some(set) = self.state.faces.set_mut(face) {
            stamp.stamp(set);
        }
    }

    /// Have the tables of face `face` acknowledge the slices of the next record through `handoff`,
    /// that of the link the record came in on: the counters a slice is owed are the ones the peer
    /// named on that link, whatever other links carry the face
    /// (`io/zenoh-transport/src/common/shm/interop.rs` @ `pub struct LinkShmHandoffConfig {`). The
    /// tables are written only where another link's record came before it; the queries' stands for
    /// each, as they are written together (`acknowledge_through`).
    #[cfg(all(feature = "transport-shm", wz_face_joins))]
    pub(super) fn acknowledge_by(&mut self, face: HeldFace, handoff: LinkHandoff) {
        if let Some(set) = self.state.faces.set_mut(face) {
            if !set.peer.queries.acknowledges_shm_through(handoff.as_ref()) {
                acknowledge_through(set, handoff);
            }
        }
    }

    /// Have the tables of face `face` take `event`, its link's report of how an undeclared
    /// id is read (`FaceRow::follow_link`); a face the face table no longer holds takes
    /// nothing.
    #[cfg(any(feature = "static-key-ids", feature = "shared-key-ids"))]
    pub(super) fn follow_link(&mut self, face: HeldFace, event: IterationEvent<'_, '_>) {
        // What a number shows of the peer is heard where it is read by none (`Session::shows_list`).
        #[cfg(feature = "shared-key-ids")]
        let event = match event {
            IterationEvent::KeyTable(reading) => IterationEvent::KeyTable(reading.until_shown()),
            other => other,
        };
        if let Some(set) = self.state.faces.set_mut(face) {
            set.follow_link(event);
        }
    }

    /// One iteration's event of face `face` that is no record: no plane reads one, since every
    /// record is lent and handed by its kind (`Self::dispatch_record`), so the declaration
    /// watches are told what the face's last records declared, and what the peer declared is read
    /// as missing one where the link may have lost it.
    pub(super) fn dispatch_event(&mut self, face: HeldFace, event: IterationEvent<'_, '_>) {
        // A record is no event: every sink hands it by its kind (`Self::dispatch_record`).
        debug_assert!(
            !matches!(event, IterationEvent::InPlace(_)),
            "a lent record handed to the planes as an event"
        );
        #[cfg(feature = "declarations-synced-event")]
        let was_final = declarations_final(&self.state.faces, face);
        if wz_session_core::sn::GAPS_ARE_REACTED_TO
            && matches!(event, IterationEvent::DeclarationsMissed)
        {
            self.control()
                .with_face(face, true, |app, _, set, _, others| {
                    app.miss_declarations_among(&mut set.peer, &others);
                    // The answer of an ask under way may be what was lost: it lets go of nothing.
                    if set.reask.first_mut().is_some_and(|reask| reask.gap()) {
                        set.peer.remote_mut().mark_unheard(
                            wz_session_core::declare::remote::AsksKey::new(&mut |_, _| false),
                        );
                    }
                });
        }
        self.control().tell_watches_after(
            face,
            #[cfg(feature = "declarations-synced-event")]
            was_final,
        );
    }

    /// A step of the answers to a linked peer's Interests of face `face`, through `sink`, its
    /// face's actions, as one burst, nothing staged: what the face owes them after it written in
    /// `owed`, where the face's records keep it, the answer under way going on there. `read` is
    /// an Interest the face read, lent where its frame lies: its end retires what the face keeps of
    /// it, and its FUTURE half is kept where `keeps` says (a client's face of a session that asks
    /// its faces, `EngineHalf::asks_faces`; `SubscriberPeer::take_link_interest`). While `owed`,
    /// the answer to an earlier one, is under way, its CURRENT half is kept owed in the rows of the
    /// peer's side from the entity id the session numbers next (`TableViewMut::owe_link_interest`),
    /// nothing written, unless it is that one's own end or that one asked again, which ends it; it
    /// is answered from the session's tables as it is read otherwise. With no `read`, `owed` goes
    /// on from where it stopped: the rows from there the tables held when its Interest was read and
    /// hold still, then its end, the aggregated subscribers told as the kept row says of them now.
    /// Once nothing is left of the answer under way, the Interests kept owed are answered in turn,
    /// each from where the session's numbering stood at its read, until one stops where the link
    /// has no room or the turn `owed` holds is spent, which they all share
    /// (`replay::AnswerTurn`). With no `sink`, another send holding the face's place or the turn
    /// still to come, nothing is written: an answer is kept from where it stands. A face the face table no longer holds owes nothing.
    ///
    /// Answers whether `read` is the first of the link's Interests that found no row
    /// ([`asked_past_rows`]).
    #[cfg(feature = "interest-answer")]
    pub(super) fn step_link_answer<S: ResponseSink + DeclareReplySink>(
        &mut self,
        face: HeldFace,
        read: Option<&wz_session_core::driver_loop::InPlaceRecord<'_, '_>>,
        owed: &mut super::replay::OwedAnswers,
        keeps: bool,
        sink: Option<&S>,
    ) -> bool {
        use super::replay::{answer_link_from, AnswerProgress, OwedAnswer, OwedAnswers, PutOff};
        use wz_session_core::pubsub::{OnLinkInterest, OnOwedInterest};
        use wz_session_core::wireexpr_resolve::ComposeRoom;
        let SessionState {
            faces,
            app,
            #[cfg(all(test, feature = "std"))]
            delivery,
            ..
        } = &mut *self.state;
        let app: &mut App<Abi> = app;
        let Some(set) = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut delivery.counts,
            faces,
            face,
        ) else {
            *owed = OwedAnswers::default();
            return false;
        };
        let was_past = asked_past_rows(set);
        let link = super::link_sets::face_link(set);
        // Nothing of the link is touched without its place, the burst's window among it.
        let burst = sink.map(|sink| (sink, sink.begin_burst()));
        match read.map(|record| (record, record.interest())) {
            None => {
                if let Some(under_way) = owed.head.as_mut() {
                    if let Some(sink) = sink {
                        let id = under_way.id();
                        let in_row = under_way.key_in_row();
                        // What the kept row holds of the aggregated subscribers now decides
                        // whether the end tells them: a subscriber declared meanwhile told them
                        // by the row's id, and one gone meanwhile may have left none for them to
                        // stand for.
                        let untold = if under_way.takes_back() {
                            None
                        } else {
                            set.peer
                                .subscribers_mut()
                                .link_interest_untold(&app.tables, id)
                        };
                        let progress = match untold {
                            Some(tell) => under_way.progress().aggregated_subscribers(tell),
                            None => under_way.progress(),
                        };
                        let mut side = set.peer.subscribers_mut();
                        let key = if in_row { side.under_way_key(id) } else { None };
                        let asked = under_way.asked(key);
                        let (told, stopped) = super::replay::answer_link(
                            &app.tables,
                            &asked,
                            progress,
                            link,
                            sink,
                            &mut owed.turn,
                        );
                        side.hold_link_interest_told(id, told);
                        match stopped {
                            Some(progress) => under_way.went(progress),
                            None => {
                                owed.head = None;
                                if in_row {
                                    side.end_under_way(id);
                                }
                            }
                        }
                    }
                }
            }
            Some((_, None)) => {}
            Some((record, Some(interest)))
                if owed
                    .head
                    .as_ref()
                    .is_some_and(|under_way| !under_way.answers(interest.interest_id)) =>
            {
                let made_from = app.tables.next_entity_id();
                set.peer.subscribers_mut().owe_link_interest(
                    &mut app.tables,
                    interest,
                    record.sender(),
                    keeps,
                    made_from,
                    app.room.buffer(&mut Default::default()),
                );
            }
            // The answer under way of this Interest's id, if any, is let go of: its end or its
            // asking again ends it.
            Some((record, Some(interest))) => {
                if owed.head.as_ref().is_some_and(OwedAnswer::key_in_row) {
                    set.peer
                        .subscribers_mut()
                        .end_under_way(interest.interest_id);
                }
                owed.head = None;
                set.peer.subscribers_mut().take_link_interest(
                    &mut app.tables,
                    interest,
                    record.sender(),
                    keeps,
                    OnLinkInterest::new(&mut |tables, asked| {
                        answer_link_from(
                            tables,
                            asked,
                            AnswerProgress::start(tables),
                            link,
                            sink,
                            owed,
                        )
                    }),
                    app.room.buffer(&mut Default::default()),
                );
            }
        }
        while owed.head.is_none()
            && set
                .peer
                .subscribers_mut()
                .answer_owed_link_interest(OnOwedInterest::new(&mut |asked, made_from, told| {
                    let start = AnswerProgress::made_from(made_from);
                    answer_link_from(
                        &app.tables,
                        asked,
                        if told {
                            start.aggregated_subscribers(false)
                        } else {
                            start
                        },
                        link,
                        sink,
                        owed,
                    )
                }))
        {}
        if let Some((sink, burst)) = burst {
            sink.end_burst(burst);
        }
        owed.full = owed.head.is_some() && set.peer.subscribers_mut().link_interests_full();
        owed.put_off = PutOff::default();
        !was_past && asked_past_rows(set)
    }

    /// Whether an Interest of face `face`, lent where its frame lies, is kept only in the row of one its
    /// peer ended, whose declarations are then owed their end (`TableViewMut::end_one_for`): the step
    /// that writes it, or takes it as the answer under way, is made before the Interest is read.
    #[cfg(feature = "interest-answer")]
    #[inline(never)]
    pub(super) fn end_one_for(
        &mut self,
        face: HeldFace,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
    ) -> bool {
        use wz_session_core::wireexpr_resolve::ComposeRoom;
        let SessionState {
            faces,
            app,
            #[cfg(all(test, feature = "std"))]
            delivery,
            ..
        } = &mut *self.state;
        let app: &mut App<Abi> = app;
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut delivery.counts,
            faces,
            face,
        );
        set.zip(record.interest()).is_some_and(|(set, interest)| {
            set.peer.subscribers_mut().end_one_for(
                &app.tables,
                interest,
                record.sender(),
                app.room.buffer(&mut Default::default()),
            )
        })
    }

    /// A linked peer's Interest of face `face`, lent where its frame lies, read by a session that
    /// answers an id once while its answer is owed (`repeated-current-interest`), nothing written:
    /// its end and its FUTURE half taken as [`Self::step_link_answer`] takes them, and its CURRENT
    /// half put off to the end of its frame, kept owed in the rows of the peer's side from the
    /// entity id the session numbers next (`TableViewMut::owe_link_interest_once`). One that asks
    /// what `owed`, the answer under way, asks leaves it going on, and any other of its id lets it
    /// go. What the face owes after it, as that step says it, written in `owed`, where the face's
    /// records keep it, and answered with what that step says of the peer; `None`, `owed` left as it
    /// is, where no row could keep it owed, for it to be answered as it is read. A face the face
    /// table no longer holds owes nothing.
    #[cfg(feature = "interest-answer")]
    #[inline(never)]
    pub(super) fn owe_link_interest_once(
        &mut self,
        face: HeldFace,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
        owed: &mut super::replay::OwedAnswers,
        keeps: bool,
    ) -> Option<bool> {
        use super::replay::OwedAnswers;
        use wz_session_core::pubsub::OnceRead;
        use wz_session_core::wireexpr_resolve::ComposeRoom;
        let interest = record.interest()?;
        let SessionState {
            faces,
            app,
            #[cfg(all(test, feature = "std"))]
            delivery,
            ..
        } = &mut *self.state;
        let app: &mut App<Abi> = app;
        let Some(set) = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut delivery.counts,
            faces,
            face,
        ) else {
            *owed = OwedAnswers::default();
            return Some(false);
        };
        let was_past = asked_past_rows(set);
        let made_from = app.tables.next_entity_id();
        let read = set.peer.subscribers_mut().owe_link_interest_once(
            &mut app.tables,
            interest,
            record.sender(),
            keeps,
            made_from,
            owed.head
                .as_ref()
                .filter(|head| !head.key_in_row() && !head.takes_back())
                .map(|head| head.asked(None)),
            app.room.buffer(&mut Default::default()),
        );
        match read {
            OnceRead::NoRoom => return None,
            OnceRead::AsUnderWay => {}
            OnceRead::Taken => {
                if owed
                    .head
                    .as_ref()
                    .is_some_and(|head| head.answers(interest.interest_id))
                {
                    owed.head = None;
                }
            }
        }
        owed.full = owed.head.is_some() && set.peer.subscribers_mut().link_interests_full();
        let mut put_off = super::replay::PutOff::default();
        put_off.put_off();
        owed.put_off = put_off;
        Some(!was_past && asked_past_rows(set))
    }

    /// A peer's Interest of face `face`, lent where its frame lies, read for the key expressions
    /// its link is told (`key-declaration-demand`): one that asks for key expressions, later or
    /// now and later, handed to `note` with its key resolved through the peer's names and the
    /// session's own, and its end as one, as zenoh's face keeps them
    /// (`zenoh/src/net/routing/dispatcher/interests.rs` @
    /// `if options.keyexprs() && mode != &InterestMode::Current {`). One that asks for them now
    /// alone keeps nothing, nor one whose key names a declaration the peer never made or is past
    /// the session's longest key: the keys it would let the link be told go whole. A face the
    /// face table no longer holds reads nothing.
    #[cfg(feature = "keyexpr-declare-on-interest")]
    pub(super) fn note_key_interest(
        &mut self,
        face: HeldFace,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
        note: &mut dyn FnMut(wz_session_core::shared_key_ids::KeyInterest<'_>),
    ) {
        use wz_session_core::shared_key_ids::KeyInterest;
        use wz_session_core::wireexpr_resolve::ComposeRoom;
        let Some(interest) = record.interest() else {
            return;
        };
        let Ok(id) = wz_session_core::wire_id::InterestId::try_from(interest.interest_id) else {
            return;
        };
        let Some(body) = wz_session_core::interest_build::interest_body(&interest.header_c_or_f)
        else {
            note(KeyInterest::Ends(id));
            return;
        };
        if !body.ke() || !interest.f() {
            return;
        }
        let SessionState {
            faces,
            app,
            #[cfg(all(test, feature = "std"))]
            delivery,
            ..
        } = &mut *self.state;
        let app: &mut App<Abi> = app;
        let Some(set) = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut delivery.counts,
            faces,
            face,
        ) else {
            return;
        };
        let mut frame = Default::default();
        let key = match body.keyexpr.as_option() {
            None => None,
            Some(named) => {
                let own = wz_session_core::pubsub::LocalSubscribers::own_space(&app.tables);
                let spaces = set
                    .peer
                    .subscribers()
                    .mapping_spaces_over(own)
                    .in_declarations()
                    .from_sender(record.sender());
                match wz_session_core::wireexpr_resolve::resolve_wireexpr_viewed(
                    &named.body,
                    spaces,
                    app.room.buffer(&mut frame),
                ) {
                    Ok(Some(key)) => Some(key),
                    Ok(None) | Err(_) => return,
                }
            }
        };
        note(KeyInterest::Asks { id, key });
    }

    /// A Response or a ResponseFinal of face `face` lent where its frame lies
    /// ([`super::lent_reply`]), handed to the face's pending gets alone, the one plane that reads a
    /// reply, as a Push is handed to the subscribers' plane alone ([`Self::dispatch_push`]). The
    /// legs and the gets' rows it writes are the session's own asks, so it stages nothing for the
    /// face's peer. A face the face table no longer
    /// holds hears nothing. Whether a column's get is left to other faces by it
    /// ([`leaves_columns`]).
    #[cfg(feature = "query")]
    pub(super) fn dispatch_reply(
        &mut self,
        face: HeldFace,
        #[cfg(wz_group_senders)] sender: Option<wz_session_core::session_zid::SessionZid>,
        #[cfg(feature = "group")] names: wz_session_core::wire_id::RequestNames,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
    ) -> bool {
        let left = self.control().take_lent_answer(
            face,
            #[cfg(wz_group_senders)]
            sender,
            #[cfg(feature = "group")]
            names,
            record,
        );
        // A Response is counted where its face is looked up (`Self::reply_face`).
        #[cfg(all(test, feature = "std"))]
        if record.response_id().is_none() {
            self.state.delivery.counts.replies_alone += 1;
        }
        left
    }

    /// A Push of face `face` lent where its frame lies, read into the sample its subscribers are
    /// handed, over the frame and `key`, the key written there wherever it does not lie in the frame
    /// (`SubscriberPeer::lend_in_place_apart`), for a walk that hands it to one subscriber at a
    /// time with the session let go of (`pinned`): the sample borrows nothing of the face's peer,
    /// whose row another hold of the session writes meanwhile. A face the face
    /// table no longer holds lends nothing. `came` is written, for the walk of the subscribers
    /// after it: what the delivery plan of the Push's key named, where the Push names a key its
    /// peer declared by its id alone (`SessionTables::read_plan`); the class the face's peer is
    /// gated by and the link it is heard through, read in the one lookup of the face the lend
    /// makes.
    #[cfg(feature = "push")]
    pub(super) fn lend_push<'r, 'a: 'r>(
        &mut self,
        face: HeldFace,
        record: &wz_session_core::driver_loop::InPlaceRecord<'a, '_>,
        key: wz_session_core::wireexpr_resolve::KeyexprOut<'r>,
        came: &mut PushCame,
    ) -> LentPush<'r> {
        let Some((set, tables)) = self.push_face(face, came) else {
            return Ok(None);
        };
        set.peer
            .subscribers_mut()
            .lend_in_place_apart(tables, record, key, &mut came.0)
    }

    /// The key `parts` name on the link of face `face`, as [`Self::lend_push`] reads a Push's, told to
    /// `told` where it lies, `came` written as there: for a Push known by its bytes but for its key
    /// (`repeats`). What `told` answers; `None` where the read of the whole Push is to say what becomes
    /// of it.
    #[cfg(wz_push_runs)]
    pub(super) fn push_key<R>(
        &mut self,
        face: HeldFace,
        parts: &wz_session_core::wireexpr_resolve::ViewedParts<'_>,
        came: &mut PushCame,
        told: impl FnOnce(&str) -> R,
    ) -> Option<R> {
        let (set, tables) = self.push_face(face, came)?;
        set.peer
            .subscribers_mut()
            .key_in_place(tables, parts, &mut came.0, told)
    }

    /// The face `face`, looked up once for a Push of it, and the tables its key is read against and
    /// its subscribers stand in: `came` is written its class and its link. `None` for a face the face
    /// table no longer holds.
    #[cfg(feature = "push")]
    #[inline(always)]
    fn push_face(
        &mut self,
        face: HeldFace,
        came: &mut PushCame,
    ) -> Option<(&mut FaceRow, &super::CoopTables<Abi>)> {
        // Once in `u32::MAX` moves of the rows: every face's plans are forgotten as the tables'
        // count starts again, before any plan is read under it.
        if self.state.app.tables.plans_turn_due() {
            let faces = &self.state.faces;
            self.state
                .app
                .tables
                .turn_plans(|| faces.each(OnFace::new(&mut |_, face| face.peer.forget_plans())));
        }
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        )?;
        (came.1, came.2) = (
            set.peer.subscribers().class(),
            super::link_sets::face_link(set),
        );
        Some((set, &self.state.app.tables))
    }

    /// Have the next query of face `face` asked by `proven`, the zid the link it came in on proved
    /// (`QueryPeer::set_requester`). Said ahead of each query, as a face several links carry has
    /// one set of tables and each link proves its own peer or none.
    #[cfg(feature = "session-close-ingress")]
    pub(super) fn ask_as(
        &mut self,
        face: HeldFace,
        proven: Option<[u8; wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES]>,
    ) {
        if let Some(set) = self.state.faces.set_mut(face) {
            set.peer.queries.set_requester(proven);
        }
    }

    /// The query of the Request of face `face` that `record` lends, read over the frame, the face's
    /// peer and `room` under one lookup of the face, for a read that hands it to each queryable it
    /// reaches with the session let go of (`queries`), the Request arriving at `finals`. `None`
    /// for a Request no queryable is handed, what it owes told to `finals`, and for a face the face
    /// table no longer holds; `OwedToProjection` for one the lent form does not represent.
    // Out of line: the room the Request is read in is given back here, and not held by the frame
    // the queryables are called under.
    #[cfg(feature = "queryable")]
    #[inline(never)]
    pub(super) fn pin_request<'s, 'r: 's, 'f: 'r>(
        &'s mut self,
        face: HeldFace,
        record: &wz_session_core::driver_loop::InPlaceRecord<'r, 'f>,
        room: Option<wz_session_core::wireexpr_resolve::KeyexprOut<'s>>,
        finals: &mut impl RequestFinals,
    ) -> Result<
        Option<wz_session_core::query::pinned::PinnedQuery<'s>>,
        wz_session_core::driver_loop::OwedToProjection,
    > {
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        );
        let app = &*self.state.app;
        let Some(face) = looked else {
            return Ok(None);
        };
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&app.tables);
        // The aliases are read and the queries written in one lend of the peer's tables, so the
        // spaces the pinned query keeps borrow only the aliases.
        let wz_session_core::peer_tables::PeerTablesMut {
            subscribers,
            queries,
            ..
        } = face.peer.views_mut();
        let spaces = subscribers.into_shared().mapping_spaces_over(own);
        queries.pin_request_in_place(record, spaces, room, finals)
    }

    /// The next declaration of `rows` the peer of face `face` still holds
    /// (`MemberRows::next_in`): `None` with none left, or a face the face table no longer holds.
    #[cfg(feature = "group")]
    pub(super) fn next_member_row(
        &mut self,
        face: HeldFace,
        rows: &mut wz_session_core::multicast_member_scope::MemberRows,
    ) -> Option<wz_session_core::multicast_member_scope::Retraction> {
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        )?;
        rows.next_in(&looked.peer)
    }

    /// The key `parts` name in the record `sender` sent on face `face`, as its two texts on end
    /// (`ViewedParts::named`). `None` for a key that does not resolve, and a face the face table no
    /// longer holds.
    #[cfg(any(
        feature = "push",
        feature = "queryable",
        feature = "query",
        feature = "declare"
    ))]
    #[inline(never)]
    fn key_parts<'k>(
        &'k mut self,
        face: HeldFace,
        sender: u64,
        parts: &wz_session_core::wireexpr_resolve::ViewedParts<'k>,
    ) -> Option<(&'k str, &'k str)> {
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        )?;
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
        let spaces = looked.peer.subscribers().mapping_spaces_over(own);
        parts.named(&spaces.from_sender(sender))
    }

    /// The bytes of the key `parts` name in the record `sender` sent on face `face`, read as that
    /// record's dispatch reads it and composed nowhere: what the hand of a record whose key is past
    /// the row it is composed in asks. `None` for a key that does not resolve, and a face the face
    /// table no longer holds.
    #[cfg(any(
        feature = "push",
        feature = "queryable",
        feature = "query",
        feature = "declare"
    ))]
    pub(super) fn composed_key_len(
        &mut self,
        face: HeldFace,
        sender: u64,
        parts: &wz_session_core::wireexpr_resolve::ViewedParts<'_>,
    ) -> Option<usize> {
        let (base, rest) = self.key_parts(face, sender, parts)?;
        Some(base.len().saturating_add(rest.len()))
    }

    /// The key `parts` name in the record `sender` sent on face `face`, read as
    /// [`Self::composed_key_len`] reads it, and held at its own length in the session's key arena where
    /// it is past the row it is composed in.
    #[cfg(any(feature = "push", feature = "queryable", feature = "query"))]
    #[cold]
    #[inline(never)]
    pub(super) fn long_key(
        &mut self,
        face: HeldFace,
        sender: u64,
        parts: &wz_session_core::wireexpr_resolve::ViewedParts<'_>,
    ) -> LongKeyRead {
        let keys = LentKeys::from(self.state.keys);
        let Some((base, rest)) = self.key_parts(face, sender, parts) else {
            return LongKeyRead::Unnamed;
        };
        let len = base.len().saturating_add(rest.len());
        if parts.id == 0 || len <= wz_session_core::wireexpr_resolve::KeyexprRow::CAPACITY {
            return LongKeyRead::Short;
        }
        match KeyMaker::joined(&keys, base, rest) {
            Some(key) => LongKeyRead::Long(key),
            None => LongKeyRead::NoRoom {
                #[cfg(any(feature = "push", feature = "query"))]
                len,
            },
        }
    }

    /// The key the Request of face `face` that `record` lends names, read over the aliases of the
    /// face's peer and the session's own under one lookup of the face, as its dispatch reads it
    /// (`Self::pin_request`): what a Request the reader keeps for its dispatch later is kept under
    /// (`parked`), so no declaration the peer makes or lets go of meanwhile names it another way.
    /// `None` for a record that is no Request, a key that does not resolve or that `room` is too
    /// short for, and a face the face table no longer holds.
    #[cfg(wz_owes_answers)]
    pub(super) fn request_key<'k, 'f: 'k>(
        &'k mut self,
        face: HeldFace,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, 'f>,
        room: wz_session_core::wireexpr_resolve::KeyexprOut<'k>,
    ) -> Option<&'k str> {
        let (_, key) = record.request_key()?;
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        )?;
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
        let spaces = looked
            .peer
            .subscribers()
            .mapping_spaces_over(own)
            .from_sender(record.sender());
        key.resolve(spaces, room).ok().flatten()
    }

    /// The key `key` names in the record `sender` sent on the group's face `face`, as text: read over
    /// what that member declared, the session's list where its numbers are read by it, and the
    /// session's own. `None` for a number that names none, and a face the face table no longer holds.
    #[cfg(all(feature = "group", feature = "router"))]
    pub(super) fn member_key(
        &mut self,
        face: HeldFace,
        sender: u64,
        key: wz_session_core::judged::JudgedKey<'_>,
    ) -> Option<alloc::string::String> {
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        )?;
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
        let spaces = looked.peer.subscribers().mapping_spaces_over(own);
        key.resolve_in(spaces.from_sender(sender))
    }

    /// The key the record of face `face` whose facts are `facts` names, read over the aliases of
    /// the face's peer and the session's own under one lookup of the face: what the session's
    /// ingress rules judge the record by. `None` for a record that names no key, an alias the
    /// face's peer never declared, and a face the face table no longer holds.
    #[cfg(feature = "interceptors")]
    pub(super) fn governed_key(
        &mut self,
        face: HeldFace,
        facts: &wz_router_core::interceptor::JudgedFacts<'_>,
    ) -> Option<alloc::string::String> {
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        )?;
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
        wz_router_core::interceptor::keyexpr::resolve_governed_keyexpr_in(
            facts,
            looked.peer.subscribers().mapping_spaces_over(own),
        )
    }

    /// The owned projection of the Push of face `face` that `record` lends, which the lent form
    /// does not represent (`OwedToProjection`): the sample its owned form delivers, `came`'s
    /// class and link written as [`Self::lend_push`] writes them; no plan is read for it. A face the face table no longer holds projects
    /// nothing.
    #[cfg(feature = "push")]
    pub(super) fn project_push(
        &mut self,
        face: HeldFace,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
        came: &mut PushCame,
    ) -> Option<wz_session_core::sample::Sample> {
        let (set, tables) = self.push_face(face, came)?;
        set.peer.subscribers_mut().project_in_place(tables, record)
    }

    /// The face `face`, looked up once for the whole hand of a Response of it
    /// (`Session::hand_reply`): its set and the session's tables, which the reply's read and its
    /// admission both go through. `None` for a face the face table no longer holds.
    #[cfg(feature = "query")]
    pub(super) fn reply_face(&mut self, face: HeldFace) -> Option<ReplyFace<'_, Abi>> {
        // Handed to the gets alone, as a ResponseFinal is (`Self::dispatch_reply`).
        #[cfg(all(test, feature = "std"))]
        {
            self.state.delivery.counts.replies_alone += 1;
        }
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        )?;
        Some(ReplyFace {
            at: face.at(),
            set,
            tables: &mut self.state.app.tables,
        })
    }

    /// The stack `reply` is admitted to its get with and handed on with: its own, completed by
    /// what the get's options state completes it (`QueryOptions::with_reply_arrival`), here,
    /// ahead of the consolidation that may hold the reply until the get ends, as upstream's node
    /// records a reply's receive on its arrival. `None` for a reply its get completes nothing of,
    /// one that carries no stack, and one that names no get. A peer's reply is completed over the
    /// face its hand looked up (`ReplyFace::arrived_stack`); a routed reply and the session's own
    /// are completed here.
    #[cfg(all(
        feature = "query",
        feature = "pubsub-ts-stack",
        any(feature = "router", feature = "local-queryable")
    ))]
    pub(super) fn arrived_stack(
        &self,
        reply: &wz_session_core::reply_sink::ReplyRef<'_>,
    ) -> Option<wz_session_core::ts_stack::TsStack> {
        arrived_stack_in(&self.state.app.tables, reply)
    }

    /// Admit `reply`, made by one of the session's own queryables, to the get its leg on the
    /// session's own queryables names, as [`ReplyFace::admit`] admits a peer's.
    #[cfg(feature = "local-queryable")]
    pub(super) fn admit_local_reply(
        &mut self,
        reply: &wz_session_core::reply_sink::ReplyRef<'_>,
    ) -> Option<GetCall<Abi>> {
        let get = wz_session_core::session_tables::get_of_request(reply.rid)?;
        admit_to(
            &mut self.state.app.tables,
            get,
            GetKind::Query,
            LOCAL_PLACE,
            (None, 0),
            reply,
            #[cfg(wz_leaves_answers)]
            &mut None,
        )
        .call()
    }

    /// The session's own queryables owe the leg `rid` names no more: it ends, and with it that leg
    /// of its get's row, the last ending the get answered. Whether a column's get is left to the faces
    /// by it ([`leaves_columns`]).
    #[cfg(feature = "local-queryable")]
    pub(super) fn end_local_leg(&mut self, rid: wz_session_core::wire_id::RequestId) -> bool {
        own_get_of(&self.state.app.tables, rid).is_some_and(|get| {
            // A get already ended or retired, or no longer owed by the session's own queryables,
            // has no leg left to end there: nothing to say.
            let left = self.state.app.tables.answer_leg(get, LOCAL_PLACE);
            leaves_columns(&self.state.app.tables, get, left)
        })
    }

    /// Admit `reply`, which the router routed to the session's get its leg on the router names, as
    /// [`ReplyFace::admit`] admits a peer's.
    #[cfg(all(feature = "query", feature = "router"))]
    pub(super) fn admit_routed_reply(
        &mut self,
        reply: &wz_session_core::reply_sink::ReplyRef<'_>,
    ) -> Option<GetCall<Abi>> {
        let get = wz_session_core::session_tables::get_of_request(reply.rid)?;
        admit_to(
            &mut self.state.app.tables,
            get,
            GetKind::Query,
            ROUTER_PLACE,
            (None, 0),
            reply,
            #[cfg(wz_leaves_answers)]
            &mut None,
        )
        .call()
    }

    /// The router owes the liveliness get `get` names no more tokens: its leg there ends, and with
    /// it the get, where that leg was its last.
    #[cfg(all(feature = "router", feature = "liveliness-get"))]
    pub(super) fn end_routed_snapshot(&mut self, get: PendingGetHandle) {
        // A get already ended or retired has no leg left to end there: nothing to say.
        let _ = self.state.app.tables.answer_leg(get, ROUTER_PLACE);
    }

    /// The router owes the leg `rid` names no more: it ends, and with it that leg of its get's
    /// row, the last ending the get answered.
    #[cfg(all(feature = "query", feature = "router"))]
    pub(super) fn end_routed_leg(&mut self, rid: wz_session_core::wire_id::RequestId) {
        if let Some(get) = routed_get_of(&self.state.app.tables, rid) {
            // A get already ended or retired, or no longer owed by the router, has no leg left
            // to end there: nothing to say.
            let _ = self.state.app.tables.answer_leg(get, ROUTER_PLACE);
        }
    }

    /// The query of `request`, the owned projection of a Request of face `face` the lent form
    /// does not represent, read for a walk that hands it to each
    /// queryable it reaches with the session let go of (`queries`), what the Request does not
    /// hold kept in `room` and what a queryable is shown of it in `asked` (`QueryPeer::pin_request`): it borrows the face's peer, as long as
    /// the session is held, the Request arriving at `finals`. `None`, with what the Request owes
    /// told to `finals`, for one no queryable is handed, and for a face the face table no longer
    /// holds.
    #[cfg(feature = "queryable")]
    pub(super) fn pin_owned_query<'s, 'q: 's>(
        &'s mut self,
        face: HeldFace,
        request: &'q wz_session_core::wire::RequestOwned,
        room: &'q mut wz_session_core::query::pinned::QueryRoom,
        asked: &'q mut Option<wz_session_core::query::pinned::AskedQuery<'q>>,
        finals: &mut impl RequestFinals,
    ) -> Option<wz_session_core::query::pinned::PinnedQuery<'s>> {
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        )?;
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
        // As `Self::pin_request`: one lend of the peer's tables, read and written apart.
        let wz_session_core::peer_tables::PeerTablesMut {
            subscribers,
            queries,
            ..
        } = set.peer.views_mut();
        let spaces = subscribers.into_shared().mapping_spaces_over(own);
        queries.pin_request(request, spaces, room, asked, finals)
    }

    /// A member's Interest of the group whose face is `face`, lent where its frame lies
    /// (`record`), read as the ask `answer` answers from the session's tables
    /// (`group::GroupNotes::answer_member`) and handed to no plane: the group keeps nothing of it, as
    /// zenoh-pico's multicast answer keeps nothing (`vendor/zenoh-pico/src/session/interest.c` @
    /// `z_result_t _z_interest_process_interest(_z_session_t *zn, const _z_wireexpr_t *wireexpr,`), and what is declared later reaches the group as
    /// every declaration does. Only what it asks for of what stands is read
    /// (`wz_session_core::interest_build::asks_what_stands`). Its key is resolved through the
    /// declarations of the member that sent it and the session's own; a key that names a
    /// declaration of neither is answered with nothing, as the session core's planes drop one, and
    /// a key past the bound with the `DeclareFinal` alone, as no row's key is longer. A face the
    /// face table no longer holds answers nothing, and `answer` is not called.
    #[cfg(feature = "group")]
    pub(super) fn member_ask(
        &mut self,
        face: HeldFace,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
        answer: impl FnOnce(&super::CoopTables<Abi>, &super::replay::MemberAsk<'_>),
    ) {
        use wz_session_core::wireexpr_resolve::ComposeRoom;
        let interest = record
            .interest()
            .filter(|interest| wz_session_core::interest_build::asks_what_stands(interest));
        let Some(interest) = interest else {
            return;
        };
        let Some(body) = wz_session_core::interest_build::interest_body(&interest.header_c_or_f)
        else {
            return;
        };
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        );
        let Some(set) = looked else {
            return;
        };
        let app: &mut App<Abi> = &mut self.state.app;
        let tables = &app.tables;
        let mut frame = Default::default();
        let mut asked = super::replay::MemberAsk {
            id: interest.interest_id,
            keyexprs: body.ke(),
            subscribers: body.su(),
            queryables: body.qu(),
            tokens: body.to(),
            key: None,
        };
        if let Some(wire) = body.keyexpr.as_option() {
            let own = wz_session_core::pubsub::LocalSubscribers::own_space(tables);
            let spaces = set
                .peer
                .subscribers()
                .mapping_spaces_over(own)
                .from_sender(record.sender());
            match wz_session_core::wireexpr_resolve::resolve_wireexpr_viewed(
                &wire.body,
                spaces,
                app.room.buffer(&mut frame),
            ) {
                Ok(Some(key)) => asked.key = Some(key),
                Ok(None) => return,
                Err(_) => asked = asked.reaching_nothing(),
            }
        }
        answer(tables, &asked);
    }

    /// Keep what the Interest `record` asks for of what stands, a member's of the group whose face is `face`,
    /// owed in the rows of the group's side (`TableViewMut::owe_member_interest`): what
    /// [`Self::member_ask`] would answer, for [`Self::answer_owed_members`] to answer once the member
    /// heard a JOIN. Whether what it is owed is kept.
    #[cfg(all(feature = "group", feature = "interest-answer"))]
    pub(super) fn owe_member_ask(
        &mut self,
        face: HeldFace,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
    ) -> bool {
        use wz_session_core::wireexpr_resolve::ComposeRoom;
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        );
        let Some((set, interest)) = looked.zip(record.interest()) else {
            return true;
        };
        let app: &mut App<Abi> = &mut self.state.app;
        set.peer.subscribers_mut().owe_member_interest(
            &app.tables,
            interest,
            record.sender(),
            app.room.buffer(&mut Default::default()),
        )
    }

    /// Let go of the Interests [`Self::answer_owed_members`] answered.
    #[cfg(all(feature = "group", feature = "interest-answer"))]
    pub(super) fn let_go_owed_members(&mut self, face: HeldFace) {
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        );
        if let Some(set) = looked {
            set.peer.subscribers_mut().let_go_owed_members();
        }
    }

    /// Answer through `answer`, as [`Self::member_ask`] does, every Interest kept owed to a member of
    /// the group whose face is `face` ([`Self::owe_member_ask`]), which stays kept
    /// ([`Self::let_go_owed_members`]).
    #[cfg(all(feature = "group", feature = "interest-answer"))]
    pub(super) fn answer_owed_members(
        &mut self,
        face: HeldFace,
        answer: &mut dyn FnMut(&super::CoopTables<Abi>, &super::replay::MemberAsk<'_>),
    ) {
        use wz_session_core::pubsub::LinkKey;
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &mut self.state.faces,
            face,
        );
        let Some(set) = looked else {
            return;
        };
        let tables = &self.state.app.tables;
        set.peer
            .subscribers_mut()
            .answer_owed_members(&mut |read, keyexprs| {
                let asked = super::replay::MemberAsk {
                    id: read.id,
                    keyexprs,
                    subscribers: read.subscribers,
                    queryables: read.queryables,
                    tokens: read.tokens,
                    key: match read.key {
                        LinkKey::Key(key) => Some(key),
                        LinkKey::Every | LinkKey::PastBound => None,
                    },
                };
                let past = matches!(read.key, LinkKey::PastBound);
                let asked = if past {
                    asked.reaching_nothing()
                } else {
                    asked
                };
                answer(tables, &asked);
            });
    }

    /// Admit `reply`, a token alive, to the row of the snapshot `get` names on its leg at the place of
    /// `token`, the place and the id a table there holds or would hold the token under, as
    /// [`ReplyFace::admit`] admits a peer's reply: the call begun for it, to make once the session is
    /// let go of. The place is the face's whose Declare the token was claimed from
    /// (`ControlParts::dispatch_declare_record`), read with no look at the face and no other at the
    /// snapshot, both standing under the hold the claim was made under; the session itself's
    /// ([`LOCAL_PLACE`]) for one of its own tokens; or the router's, whose ids name none. A snapshot no
    /// longer standing, or that the place owes nothing more, begins none, and neither does one handed
    /// the token over another link of its node (`SessionTables::was_told`).
    #[cfg(feature = "liveliness-get")]
    pub(super) fn admit_token(
        &mut self,
        get: PendingGetHandle,
        token: (usize, u64),
        reply: &wz_session_core::reply_sink::ReplyRef<'_>,
        #[cfg(wz_leaves_answers)] taken: &mut Option<Reserved<Abi>>,
    ) -> wz_session_core::session_tables::ReplyAdmitted<GetCall<Abi>> {
        #[cfg(wz_counts_others)]
        use wz_session_core::session_tables::ReplyAdmitted;
        let (at, _) = token;
        #[cfg(wz_counts_others)]
        let said = self.said_beside(get, token);
        #[cfg(wz_counts_others)]
        let told = said.as_ref().and_then(|(node, id, _)| {
            Some(wz_session_core::reply_hold::TokenTold {
                node: node.as_slice(),
                id: *id,
                at: u32::try_from(at).ok()?,
            })
        });
        #[cfg(wz_counts_others)]
        if let Some(told) = &told {
            if self.state.app.tables.was_told(get, reply.keyexpr, told) {
                return ReplyAdmitted::Dropped;
            }
        }
        let admitted = admit_to(
            &mut self.state.app.tables,
            get,
            GetKind::Snapshot,
            at,
            (None, 0),
            reply,
            #[cfg(wz_leaves_answers)]
            taken,
        );
        #[cfg(wz_counts_others)]
        if let (Some(told), Some((_, _, true))) = (&told, &said) {
            // One that found no room was not handed: the answer over the other link is.
            if !matches!(admitted, ReplyAdmitted::Dropped | ReplyAdmitted::Lost) {
                self.state.app.tables.keep_told(get, reply, told);
            }
        }
        admitted
    }

    /// The node of the token `token`, a place and the id of it there, answering the snapshot `get`
    /// names, with the node's own id of it and whether a face the snapshot still waits on, or may still
    /// ask, is of that node too; `None` where none is and the snapshot keeps nothing it was told, as one whose nodes
    /// have a link each never does.
    #[cfg(all(feature = "liveliness-get", wz_counts_others))]
    #[inline(never)]
    fn said_beside(
        &self,
        get: PendingGetHandle,
        token: (usize, u64),
    ) -> Option<(SessionZid, u64, bool)> {
        #[cfg(any(feature = "group", wz_issue_waits))]
        use wz_session_core::get_legs::LegColumn;
        use wz_session_core::wire_id::{entity_sender, sender_entity_id};
        let faces = &self.state.faces;
        let row = self.state.app.tables.kept_pending_get(get)?;
        // A get still being issued asks the groups after its links, which may have answered by then.
        #[cfg(any(feature = "group", wz_issue_waits))]
        let asking = row.owed().owes(ISSUE_PLACE);
        #[cfg(not(any(feature = "group", wz_issue_waits)))]
        let asking = false;
        let (at, id) = token;
        // A link's one peer stands there once.
        let once = entity_sender(id) == 0;
        // Read for the first place that may hold the token too, and by a get that keeps what it was told.
        let mut said = None;
        let mut from = 0;
        let beside = loop {
            let other = if asking {
                faces.next_standing(from).map(|(other, _)| other)
            } else {
                row.owed().next_owed(from)
            };
            if once && other == Some(at) {
                from = at.saturating_add(1);
                continue;
            }
            if other.is_none() && !row.keeps() {
                return None;
            }
            let said = said.get_or_insert_with(|| faces.said_token(token));
            let Some(other) = other else {
                break false;
            };
            if faces.token_beside(said, (other, None)).is_some() {
                break true;
            }
            from = other.saturating_add(1);
        };
        Some((said?.node?, sender_entity_id(0, id), beside))
    }

    /// Admit `reply`, the token a walk of what the session knows read at `at`
    /// ([`next_known_token`]), to the snapshot `get` names on the leg of the face it is of, or on
    /// the session itself's ([`LOCAL_PLACE`]) for its own, as [`Self::admit_token`] admits a
    /// peer's, in `taken` where that was taken for it: the call begun for it, to make once the session
    /// is let go of. A snapshot no longer standing, or that is owed nothing more there, begins none.
    #[cfg(feature = "liveliness-get")]
    pub(super) fn admit_known_token(
        &mut self,
        get: PendingGetHandle,
        at: HistoryCursor,
        reply: &wz_session_core::reply_sink::ReplyRef<'_>,
        #[cfg(wz_leaves_answers)] taken: &mut Option<Reserved<Abi>>,
    ) -> wz_session_core::session_tables::ReplyAdmitted<GetCall<Abi>> {
        #[cfg(wz_own_snapshot)]
        if at.place & OWN_TOKENS != 0 {
            return self.admit_token(
                get,
                (LOCAL_PLACE, 0),
                reply,
                #[cfg(wz_leaves_answers)]
                taken,
            );
        }
        self.admit_token(
            get,
            (at.place, at.after.unwrap_or(0)),
            reply,
            #[cfg(wz_leaves_answers)]
            taken,
        )
    }
}

/// What a walk of the tokens the session knows reads ([`next_known_token`]): a liveliness
/// subscriber's history, or what the session's own tables answer a snapshot.
#[cfg(feature = "liveliness")]
#[derive(Clone, Copy)]
pub(super) struct KnownTokens<'a> {
    /// The key a token read meets, with what its reader's row knows of it.
    pub(super) pattern: AskedKey<'a>,
    /// The links whose faces' tokens are read.
    pub(super) links: wz_session_core::link_restriction::RowLinks,
    /// The last entity id handed out before the reader's own: a token bound after a later one, a
    /// peer's or the session's own, reaches the reader as news, so its walk reads none of them. The
    /// Interest id of a snapshot the session answers itself, which is told no news, and
    /// `EntityId::MAX` for every other reader.
    pub(super) given: wz_session_core::wire_id::EntityId,
    /// The places of the faces whose tokens alone are read; every face's for none.
    #[cfg(feature = "liveliness-get")]
    pub(super) places: Option<&'a LinkLegs>,
    /// Whether the session's own tokens are read, before every face's.
    #[cfg(feature = "liveliness-to-self")]
    pub(super) own: bool,
    /// Whether the reader is handed each key once ([`read_before`]): a snapshot the session
    /// answers itself, whether or not it holds a token of its own.
    #[cfg(wz_own_snapshot)]
    pub(super) keys_once: bool,
}

#[cfg(feature = "liveliness")]
impl<'a> KnownTokens<'a> {
    /// The tokens on `pattern` of every face `links` admits.
    pub(super) const fn of_faces(
        pattern: AskedKey<'a>,
        links: wz_session_core::link_restriction::RowLinks,
    ) -> Self {
        Self {
            pattern,
            links,
            given: wz_session_core::wire_id::EntityId::MAX,
            #[cfg(feature = "liveliness-get")]
            places: None,
            #[cfg(feature = "liveliness-to-self")]
            own: false,
            #[cfg(wz_own_snapshot)]
            keys_once: false,
        }
    }

    /// Whether the tokens of the face at place `place`, whose set is `set`, are read.
    fn reads(&self, place: usize, set: &FaceRow) -> bool {
        #[cfg(feature = "liveliness-get")]
        {
            if !self.places.is_none_or(|places| places.contains(place)) {
                return false;
            }
        }
        #[cfg(not(feature = "liveliness-get"))]
        let _ = place;
        self.links.admits(super::link_sets::face_link(set))
    }
}

/// The key of the token a walk of `known` reads next from where `cursor` stands, which is moved to
/// it (`HistoryCursor::token_id`): the session's own of `app`'s tables, in the order of their rows,
/// where `known` reads them, then the faces `faces` holds, in the order of their places, that
/// `known` admits, and on each the token of the lowest id above the last one read that its peer
/// holds on a key `known`'s pattern meets. `None` once every one is read, the cursor left at the
/// last. A token read before under another row is none of them ([`read_before`]), which one whose key no
/// other row of any token says (`KnownToken::said_alone`) is not asked of. Each place is passed once
/// however many holds the walk is made in: the face read last is read on from its last token, and one
/// that went down is passed over. A face that takes a place left since holds only tokens bound since,
/// which `known` reads none of for a reader told news. The one read of the tokens the session knows, as
/// zenoh hands a history and answers a snapshot from the tokens it holds
/// (`zenoh/src/api/session.rs` @ `.remote_tokens`, `zenoh/src/net/routing/dispatcher/interests.rs`
/// @ `let other_token_matches = hats`).
#[cfg(feature = "liveliness")]
pub(super) fn next_known_token<'a, Abi: EngineCallbacks>(
    app: &'a App<Abi>,
    faces: &'a impl FaceSets,
    keys: &LentKeys,
    known: KnownTokens<'a>,
    cursor: &mut HistoryCursor,
) -> Option<&'a str> {
    let last = *cursor;
    let mut from = last.place;
    #[cfg(feature = "liveliness-to-self")]
    if from & OWN_TOKENS != 0 {
        let mut row = from & !OWN_TOKENS;
        while let Some(token) = (known.own)
            .then(|| next_own_token(app, &known.pattern, known.given, &mut row))
            .flatten()
        {
            *cursor = HistoryCursor {
                place: OWN_TOKENS | row,
                after: Some(token.id),
            };
            if token.said_alone() || !read_before(app, faces, keys, known, *cursor, &token) {
                return Some(token.key);
            }
        }
        from = 0;
    }
    while let Some((place, set)) = faces.next_standing(from) {
        from = place.saturating_add(1);
        if !known.reads(place, set) {
            continue;
        }
        let mut after = last.after.filter(|_| place == last.place);
        let tokens = set.peer.tokens();
        while let Some(token) = tokens.next_known_token(&known.pattern, known.given, after) {
            after = Some(token.id);
            let at = HistoryCursor { place, after };
            if !token.said_alone() && read_before(app, faces, keys, known, at, &token) {
                continue;
            }
            *cursor = at;
            return Some(token.key);
        }
    }
    None
}

/// Whether a walk of `known` read what it reads at `at`, `token`, under a row before that
/// one. A token its node tells over another link, or at another address, the walk reads there too is
/// one token. And what a session told its own tokens (`CoopConfig::liveliness_to_self`) hands a snapshot
/// is each key once, whoever says it (`KnownTokens::keys_once`), as zenoh's tables answer one from the
/// set of the keys they hold (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `.collect::<HashSet<_>>();`). Read from the rows on the key alone ([`tokens_beside`]), so nothing is kept
/// of what was handed: the walk reads the session's own by their rows and then the peers' by the places
/// of their faces and their ids, and one of those before `at` that it reads was handed.
// Out of line: asked of a token whose key another row holds, which few are.
#[cfg(all(feature = "liveliness", any(wz_counts_others, wz_own_snapshot)))]
#[inline(never)]
fn read_before<Abi: EngineCallbacks>(
    app: &App<Abi>,
    faces: &impl FaceSets,
    keys: &LentKeys,
    known: KnownTokens<'_>,
    at: HistoryCursor,
    token: &KnownToken<'_>,
) -> bool {
    use wz_session_core::peer_tables::TokenRow;
    #[cfg(feature = "liveliness-to-self")]
    let own = at.place & OWN_TOKENS != 0;
    #[cfg(not(feature = "liveliness-to-self"))]
    let own = false;
    #[cfg(wz_own_snapshot)]
    let by_key = known.keys_once;
    #[cfg(not(wz_own_snapshot))]
    let by_key = false;
    // One of the session's own is of no node beside it.
    if !by_key && (own || cfg!(not(wz_counts_others))) {
        return false;
    }
    #[cfg(wz_counts_others)]
    let said = (!by_key).then(|| faces.said_token((at.place, at.token_id())));
    #[cfg(wz_counts_others)]
    let same = |token| {
        said.as_ref()
            .is_none_or(|said| says_too(faces, said, token))
    };
    #[cfg(not(wz_counts_others))]
    let same = |_: (usize, u64)| true;
    let standing = |face| {
        let next = faces.next_standing(face);
        next.filter(|(place, _)| *place == face).map(|(_, set)| set)
    };
    // SAFETY: the tables are borrowed for the whole of this, and no row is written meanwhile.
    let mut on_key = unsafe { tokens_beside(keys, token) };
    let key = token.key;
    on_key.any(|token| match token {
        #[cfg(wz_own_snapshot)]
        TokenRow::Own(place) => {
            // The walk's place in the session's own is past the row it read.
            let read = !own || place.saturating_add(1) < at.place & !OWN_TOKENS;
            by_key && known.own && read && own_token_at(app, place, known.given)
        }
        #[cfg(not(wz_own_snapshot))]
        TokenRow::Own(_) => {
            let _ = app;
            false
        }
        TokenRow::Peer { face, id, .. } => {
            !own && (face, Some(id)) < (at.place, at.after)
                && standing(face).is_some_and(|set| {
                    known.reads(face, set) && set.peer.tokens().holds(id, key, known.given)
                })
                && same((face, id))
        }
    })
}

/// See the form of a build that adds faces or tells a session its own tokens: any other reads each
/// token at one place, and none before it.
#[cfg(all(feature = "liveliness", not(any(wz_counts_others, wz_own_snapshot))))]
#[inline(always)]
fn read_before<Abi: EngineCallbacks>(
    _: &App<Abi>,
    _: &impl FaceSets,
    _: &LentKeys,
    _: KnownTokens<'_>,
    _: HistoryCursor,
    _: &KnownToken<'_>,
) -> bool {
    false
}

/// Whether the row `token`, a place and the id its rows hold it under, is of the token `said` too:
/// its node's own id of it, where that node stands there under the tag the row is of
/// ([`FaceSets::token_beside`]).
#[cfg(all(feature = "liveliness", wz_counts_others))]
fn says_too(faces: &impl FaceSets, said: &SaidToken, token: (usize, u64)) -> bool {
    use wz_session_core::wire_id::{entity_sender, sender_entity_id};
    let (place, id) = token;
    // The tags of a place come in their order, so the one past the one before it is the row's own.
    let before = entity_sender(id).checked_sub(1);
    sender_entity_id(0, id) == sender_entity_id(0, said.token.1)
        && faces.token_beside(said, (place, before)) == Some(id)
}

/// Whether the member tagged `member` of the group whose face is at place `at` is held to declare
/// anything it did not say since the group was asked last, a token its answer was the end of (`tokens`)
/// among that, or one told gone with it.
#[cfg(feature = "group")]
#[cold]
#[inline(never)]
pub(super) fn leaves_unheard<Rec: RowParts>(
    faces: &FaceTable<Rec>,
    at: usize,
    member: u64,
    tokens: wz_session_core::multicast_dispatch::TokensTold,
) -> bool {
    let Some(place) = faces.get(at) else {
        return false;
    };
    let peer = &place.row.peer;
    #[cfg(feature = "liveliness")]
    if tokens != wz_session_core::multicast_dispatch::TokensTold::Unknown
        && peer.tokens().holds_let_go(member)
    {
        return true;
    }
    let mut rows = wz_session_core::multicast_member_scope::MemberRows::unheard_of(member, tokens);
    rows.next_in(peer).is_some()
}

/// Tell `each` the id and the key of each row of the group whose face is at place `at` that holds what
/// `node` said of `kind` by the name `id`, or by `key` where the `id` names none, until it says it has
/// read enough: at each address the node stands at, by the number itself and as it is held where that
/// name stands no more (`wz_session_core::declare::remote::nameless`), or by its key among those of that
/// address (`TableView::held_by_key`), the address tagged `sender` first. A node gives a number to one
/// entity in all its life, and a key by which it names one is of one.
#[cfg(feature = "group")]
fn each_named<Rec: RowParts>(
    faces: &FaceTable<Rec>,
    at: usize,
    (node, sender): (&SessionZid, u64),
    (kind, id, key): (DeclKind, u64, Option<&str>),
    mut each: impl FnMut(u64, &str) -> bool,
) {
    use wz_session_core::declare::remote::{nameless, said_by_key};
    use wz_session_core::wire_id::sender_entity_id;
    let by_key = said_by_key(kind, id);
    let Some(place) = faces.get(at).filter(|_| !by_key || key.is_some()) else {
        return;
    };
    let remote = place.row.peer.remote();
    let (mut tag, mut after) = (sender, None);
    loop {
        let mut name = Some(id);
        while let Some(number) = name {
            let held = if by_key {
                key.and_then(|key| remote.held_by_key(kind, tag, key))
            } else {
                Some(sender_entity_id(tag, number))
            };
            let row = held.and_then(|held| Some((held, remote.key_of(kind, held)?)));
            if row.is_some_and(|(held, key)| each(held, key)) {
                return;
            }
            name = Some(nameless(number)).filter(|other| !by_key && *other != number);
        }
        let Some(other) = Rec::tag_at(faces, at, node, after) else {
            return;
        };
        (tag, after) = (other, Some(other));
    }
}

#[cfg(all(test, feature = "std", any(wz_counts_others, wz_own_snapshot)))]
std::thread_local! {
    /// How many rows of tokens this thread read: to find who says a key ([`tokens_on`]), and of the
    /// session's own to find those a key meets (`next_own_token`).
    pub(crate) static TOKEN_ROWS_READ: core::cell::Cell<usize> =
        const { core::cell::Cell::new(0) };

    /// How many keys this thread looked for by their text to find who says them ([`tokens_on`]), each
    /// a search of what the session keeps of every key.
    pub(crate) static KEYS_SOUGHT: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };

    /// How many times this thread read the node at the other end of a link (`FaceRec::peer_at`).
    pub(crate) static NODES_READ: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The rows of the tokens that say `key`, the peers' and the session's own, of the session whose keys
/// `keys` makes: no other row is read.
///
/// # Safety
/// The session's lock is held, and no row of its tables is written or let go of, while they are read.
#[cfg(all(
    feature = "liveliness",
    any(wz_counts_others, wz_own_snapshot, feature = "liveliness-by-key")
))]
pub(super) unsafe fn tokens_on(
    keys: &LentKeys,
    key: &str,
) -> impl Iterator<Item = wz_session_core::peer_tables::TokenRow> {
    #[cfg(all(test, feature = "std", any(wz_counts_others, wz_own_snapshot)))]
    KEYS_SOUGHT.set(KEYS_SOUGHT.get() + 1);
    // SAFETY: the caller's.
    counted(unsafe { wz_session_core::peer_tables::tokens_on(keys, key) })
}

/// [`tokens_on`] of the key `token` is on, which its row names: no text is looked for.
///
/// # Safety
/// As [`tokens_on`]'s.
#[cfg(all(feature = "liveliness", any(wz_counts_others, wz_own_snapshot)))]
unsafe fn tokens_beside(
    keys: &LentKeys,
    token: &KnownToken<'_>,
) -> impl Iterator<Item = wz_session_core::peer_tables::TokenRow> {
    // SAFETY: the caller's.
    counted(unsafe { token.rows_on_key(keys) })
}

/// `rows`, each counted as it is read by a test (`TOKEN_ROWS_READ`).
#[cfg(all(
    feature = "liveliness",
    any(wz_counts_others, wz_own_snapshot, feature = "liveliness-by-key")
))]
#[inline(always)]
fn counted(
    rows: wz_session_core::peer_tables::TokenRows,
) -> impl Iterator<Item = wz_session_core::peer_tables::TokenRow> {
    #[cfg(all(test, feature = "std", any(wz_counts_others, wz_own_snapshot)))]
    let rows = rows.inspect(|_| TOKEN_ROWS_READ.set(TOKEN_ROWS_READ.get() + 1));
    rows
}

/// Of the tokens on `key` that `node` is held to have said to the group whose face is at place `at`, one
/// told gone among them: whether there is any, and the least id of those `of_it` admits.
///
/// # Safety
/// As [`tokens_on`]'s.
#[cfg(all(feature = "group", feature = "liveliness"))]
unsafe fn said_on<Rec: RowParts>(
    (faces, keys): (&FaceTable<Rec>, &LentKeys),
    at: usize,
    (node, key): (&SessionZid, &str),
    of_it: impl Fn(u64) -> bool,
) -> (bool, Option<u64>) {
    use wz_session_core::peer_tables::TokenRow;
    let (mut any, mut least) = (false, None);
    // SAFETY: the caller's.
    for token in unsafe { tokens_on(keys, key) } {
        let TokenRow::Peer { face, id, .. } = token else {
            continue;
        };
        let sender = wz_session_core::wire_id::entity_sender(id);
        if face != at || Rec::node_at(faces, at, sender).as_ref() != Some(node) {
            continue;
        }
        any = true;
        if of_it(id) && least.is_none_or(|held| id < held) {
            least = Some(id);
        }
    }
    (any, least)
}

/// Hold the entity the Declare `record` names under the name it gives it, where a member of the group
/// whose face is at place `at` sent it, by an id nothing is held under, and its node is held to have
/// said it: a number names one entity in all a node's life, and so does a key by which it names one
/// under no number, wherever the node says it. So a subscriber or a queryable on the same key by the
/// same number is that one said again, and its retraction, which names no key, is of the one the
/// member said by that number before; one named by its key is taken back by it at any address.
///
/// A token is its node's and its key's, so it is held by its key too, said by another id or at another
/// address its node stands at. One held on another key that its node said by the same id elsewhere, or
/// as it was before, ends with this word where the key `record` names is one it was not held to say:
/// it is held by the id `record` names, which waits for it to be let go of
/// (`DirectSink::declare_renumbered`), so its end is told ahead of the other. It stands on, and the
/// member is asked for what it declares, where `record` leaves unsaid whether its node holds it: it
/// answers an ask it names, whose rest may yet say the token held by an id of its own, or its key is
/// held, as of a node that says all it holds again and numbers it apart at each address. One that names
/// none is never held so, though it may answer the ask for the tokens to come: an id is of one token in
/// all a node's life, so the one held by it is over whatever the rest of the answer says.
///
/// Where the node was not met last at the address that says it (`GroupNotes::is_met_last`), the word is
/// one of the life the node is in or one of a life before that came late, and nothing on the wire tells
/// which. What it declares is held as said there, it ends nothing, said there or elsewhere, and the answer
/// of the node tells; of a token it takes back there, the next JOIN of that address as well, as a node
/// need not answer for its tokens.
// Out of line: an entity comes by a name of its own, and is taken back by it.
#[cfg(feature = "group")]
#[cold]
#[inline(never)]
pub(super) fn name_entity<Abi: EngineCallbacks, Rec: RowParts>(
    app: &mut App<Abi>,
    faces: &mut FaceTable<Rec>,
    at: usize,
    record: wz_session_core::driver_loop::LentDeclare<'_, '_, '_>,
    last: bool,
) -> Named {
    use wz_session_core::declare::remote::{named_entity, named_key, said_by_key};
    use wz_session_core::extbound::answers_current_interest;
    use wz_session_core::wire_id::{entity_sender, sender_entity_id, sender_tag};
    use wz_session_core::wireexpr_resolve::ComposeRoom;
    let (sender, declare) = (record.sender(), record.view());
    let (Some(place), Some(node)) = (faces.get(at), Rec::node_at(faces, at, sender)) else {
        return Named::default();
    };
    let Some((kind, id, taken_back)) = named_entity(declare) else {
        return Named::default();
    };
    let mut frame = Default::default();
    let composed = app.room.buffer(&mut frame);
    let spaces = place.row.peer.subscribers();
    let spaces = spaces
        .mapping_spaces_of(record, &app.tables)
        .from_sender(sender);
    let (now, sender) = (sender_entity_id(sender, id), sender_tag(sender));
    let key = named_key(declare, spaces, composed);
    let by_key = said_by_key(kind, id);
    let own = key.filter(|_| by_key);
    if (last || !taken_back)
        && own.is_some_and(|key| (place.row.peer.remote().held_by_key(kind, sender, key)).is_some())
    {
        // Its Declare finds it at the address that says it.
        return Named::default();
    }
    let far = |held| entity_sender(held) != sender;
    let answer = answers_current_interest(declare.interest_id.as_option().copied());
    let token = kind == DeclKind::Token;
    #[cfg(feature = "liveliness")]
    let tokens = place.row.peer.tokens();
    #[cfg(feature = "liveliness")]
    let says_other = |held, on: &str| {
        key.is_some_and(|key| key != on)
            && tokens.holds(held, on, wz_session_core::wire_id::EntityId::MAX)
    };
    #[cfg(not(feature = "liveliness"))]
    let says_other = |_: u64, _: &str| false;
    // Found by its key, but where the word takes it back by its number and says no key of a token.
    let by_number = taken_back && !by_key && !(token && key.is_some());
    // What stands elsewhere under the number stands on till its address ends or an answer leaves it.
    let ends = if token { !taken_back } else { !last };
    // A token its member holds by another id is another token, till it takes one of them back.
    let of_it = |held| !token || taken_back || far(held);
    let (mut found, mut ended) = (None, None);
    each_named(faces, at, (&node, sender), (kind, id, key), |held, on| {
        // By the same id first, as a node that opens its transport anew says it.
        if found.is_none() && (by_number || key == Some(on)) && of_it(held) {
            found = Some(held);
        }
        let goes = |held| match token {
            true => says_other(held, on),
            false => far(held),
        };
        if ends && ended.is_none() && goes(held) {
            ended = Some(held);
        }
        found.is_some() && (!ends || ended.is_some())
    });
    #[cfg(not(feature = "liveliness"))]
    let asks = answer;
    #[cfg(feature = "liveliness")]
    let asks = match key {
        _ if !token => answer,
        None => {
            let says = |held| Rec::node_at(faces, at, entity_sender(held)) == Some(node);
            let spent = taken_back && tokens.iter().any(|(held, _)| says(held));
            let late = found.filter(|_| !last);
            return Named {
                asks: late.is_some(),
                spent,
                doubts: doubts(faces, at, late.filter(|held| !far(*held))),
            };
        }
        Some(key) => {
            // SAFETY: the tables are borrowed for the whole of this, and no row is written meanwhile.
            let (said, least) =
                unsafe { said_on((faces, place.row.peer.keys()), at, (&node, key), of_it) };
            found = found.or(least);
            answer || said
        }
    };
    // What a late word declared lies where that came from, so where it lies tells no more than the word.
    let late = !last && (found.into_iter().chain(ended)).any(|held| taken_back || far(held));
    // The token `record` names is given its name once the one that ends has left it.
    let renamed = ended.filter(|_| !asks && !late).or(found);
    if let Some((held, place)) = renamed
        .filter(|_| !(late && taken_back))
        .zip(faces.get_mut(at))
    {
        place.row.peer.remote_mut().rename(kind, held, now);
    }
    #[cfg(feature = "liveliness")]
    let doubts = {
        let of_it = |held: &u64| late && taken_back && kind == DeclKind::Token && !far(*held);
        doubts(faces, at, found.filter(of_it))
    };
    Named {
        asks: (late && (taken_back || !answer))
            || (asks && ended.is_some() && kind == DeclKind::Token),
        spent: late && taken_back,
        #[cfg(feature = "liveliness")]
        doubts,
    }
}

/// Mark the token held under `held`, of a member whose face is at place `at`, as one its node took back
/// by a word that may be late (`RemoteDeclPeer::doubt_token`). Whether there is one.
#[cfg(all(feature = "group", feature = "liveliness"))]
fn doubts<Rec: RowParts>(faces: &mut FaceTable<Rec>, at: usize, held: Option<u64>) -> bool {
    let doubted = held.zip(faces.get_mut(at));
    let doubts = doubted.is_some();
    if let Some((held, place)) = doubted {
        place.row.peer.remote_mut().doubt_token(held);
    }
    doubts
}

/// What [`name_entity`] leaves of the Declare it read.
#[cfg(feature = "group")]
#[derive(Clone, Copy, Default)]
pub(super) struct Named {
    /// Whether the member is asked for what it declares: the word may be late or what it names stands
    /// elsewhere, and nothing says what its node holds.
    pub(super) asks: bool,
    /// Whether it takes back what no word of its member says it holds, or may be late: nothing ends by it.
    pub(super) spent: bool,
    /// Whether it may be late and takes back a token said at its own address, which is marked so: the
    /// next JOIN of that address settles it.
    #[cfg(feature = "liveliness")]
    pub(super) doubts: bool,
}

/// The next of the session's own tokens, from the row `row` of `app`'s tables
/// on, that meets `pattern` and whose id is none past `given`, `row` moved past it. The ids are
/// handed out in order, so a token declared since the reader took the id after `given` is not read,
/// whichever row it took.
#[cfg(feature = "liveliness-to-self")]
fn next_own_token<'a, Abi: EngineCallbacks>(
    app: &'a App<Abi>,
    pattern: &AskedKey<'_>,
    given: wz_session_core::wire_id::EntityId,
    row: &mut usize,
) -> Option<KnownToken<'a>> {
    while let Some(token) = app.tables.tokens().next_from(row) {
        #[cfg(all(test, feature = "std", any(wz_counts_others, wz_own_snapshot)))]
        TOKEN_ROWS_READ.set(TOKEN_ROWS_READ.get() + 1);
        let key = token.key();
        if token.id() <= given && pattern.meets(key.as_str()) {
            return Some(key.token(token.id()));
        }
    }
    None
}

/// Whether the row `place` of the session's own tokens stands in `app`'s tables under an id none
/// past `given`: the ids are handed out in order, so one declared since the reader took the id after
/// `given` is not read, whichever row it took.
#[cfg(wz_own_snapshot)]
fn own_token_at<Abi: EngineCallbacks>(
    app: &App<Abi>,
    place: usize,
    given: wz_session_core::wire_id::EntityId,
) -> bool {
    let mut row = place;
    let token = app.tables.tokens().next_from(&mut row);
    token.is_some_and(|token| row == place.saturating_add(1) && token.id() <= given)
}

/// Whether a token of the session's own declared before the entity `asked` was stands in `app`'s
/// tables, whose keys `keys` makes, on the key a peer says: read off the rows on the key alone. A
/// peer that declared its token gave it a row, `held`, which names them (`tokens_beside`); the key of
/// one that said it in its answer alone is looked for ([`tokens_on`]).
#[cfg(wz_own_snapshot)]
pub(super) fn own_token_stood<Abi: EngineCallbacks>(
    app: &App<Abi>,
    keys: &LentKeys,
    asked: wz_session_core::wire_id::EntityId,
    (held, key): (Option<KnownToken<'_>>, &str),
) -> bool {
    use wz_session_core::peer_tables::TokenRow;
    let own = |token| match token {
        TokenRow::Own(place) => own_token_at(app, place, asked),
        TokenRow::Peer { .. } => false,
    };
    // SAFETY: the tables are borrowed for the whole of this, and no row is written meanwhile.
    unsafe {
        match held {
            Some(token) => !token.said_alone() && tokens_beside(keys, &token).any(own),
            None => tokens_on(keys, key).any(own),
        }
    }
}

/// Drop the application's tables: the one body every drop of their hold runs, whichever crate
/// drops it (see [`AppHold`]), so never inlined. The hold lies in the session's state, which is
/// dropped after the faces' records and before the session's arena, so every row it was lent is let
/// go of while the memory it lies in is still the session's.
///
/// # Safety
///
/// The tables are not used, or dropped, again.
#[inline(never)]
unsafe fn let_go<Abi: EngineCallbacks>(app: &mut ManuallyDrop<App<Abi>>) {
    // SAFETY: the caller's contract.
    unsafe { ManuallyDrop::drop(app) };
}

/// A face table of the registry's tests, as the engine's is to the registry: each face's set built
/// where its place lies by the registry under test, and released with the face.
#[cfg(all(test, wz_face_spans))]
pub(super) mod test_faces {
    use super::*;
    #[cfg(any(
        wz_face_spans,
        all(feature = "std", feature = "liveliness", feature = "listen")
    ))]
    use wz_session_core::face_table::FaceKind;

    /// The times the life of a test's face is counted in: nothing steps it.
    #[cfg(any(
        wz_face_spans,
        all(feature = "std", feature = "liveliness", feature = "listen")
    ))]
    const TIMES: LinkTimes = LinkTimes {
        open_timeout_ms: 1_000,
        open_counts: wz_session_core::link_life::OpenCounts::APART,
        redial_ms: None,
        dial_look_ms: 10,
        open_retry: wz_session_core::link_life::OpenRetry::Once,
        pace: wz_session_core::link_life::PaceRule::PICO,
        reconnect: wz_session_core::link_life::Reconnect::AT_ONCE,
        holds_retried_endpoint: false,
    };

    /// The declaration watches a test's session holds beside its registry.
    #[cfg(all(
        any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ),
        any(
            wz_face_spans,
            all(feature = "std", feature = "liveliness", feature = "listen")
        )
    ))]
    fn watches_beside(
        _: &DispatchDelivery<wz_capi_port::PortCallbacks>,
    ) -> wz_session_core::placed::Placed<
        crate::engine::decl_watch::DeclWatches<wz_capi_port::DeclWatchSink>,
    > {
        type Watches = crate::engine::decl_watch::DeclWatches<wz_capi_port::DeclWatchSink>;
        let limits = wz_session_core::limits::SessionLimits::defaults();
        let rows = Watches::rows(&limits).expect("the defaults admit the build's watches");
        let at = core::ptr::NonNull::from(Watches::leaked(rows, limits.max_keyexpr_bytes()));
        // SAFETY: the watches were made whole in a block that is never given back, and this owner
        // is the one that drops them.
        unsafe { wz_session_core::placed::Placed::written_at(at, |_| {}) }
    }

    /// No declaration watch: the build watches none.
    #[cfg(all(
        not(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        )),
        any(
            wz_face_spans,
            all(feature = "std", feature = "liveliness", feature = "listen")
        )
    ))]
    fn watches_beside(
        _: &DispatchDelivery<wz_capi_port::PortCallbacks>,
    ) -> crate::engine::NoDeclWatches {
        crate::engine::NoDeclWatches
    }

    /// A session's state of `app`, what the faces' departures count `departed`, the table of its faces
    /// `faces`, and the key store `keys`, as the engine's state is made: its queryables' plane and a delivery of it before it, the declaration watches of the build, and a plane of watchers of the faces with none, each
    /// the state's own and placed in memory the test leaks. What a test hands a dispatch.
    #[cfg(any(
        wz_face_spans,
        all(feature = "std", feature = "liveliness", feature = "listen")
    ))]
    pub(in crate::engine) fn state_of(
        app: super::super::AppStore<wz_capi_port::PortCallbacks>,
        departed: Departed,
        faces: FaceTable<LinklessParts>,
        keys: super::super::KeyStore,
    ) -> super::super::SessionState<LinklessParts, wz_capi_port::PortCallbacks> {
        #[cfg(feature = "queryable")]
        let plane = {
            let at = core::ptr::NonNull::from(alloc::boxed::Box::leak(
                super::super::query::leaked_plane(1),
            ));
            // SAFETY: the plane lies whole in a box that is leaked, unmoved, and this owner is its
            // one owner.
            unsafe { wz_session_core::placed::Placed::written_at(at, |_| {}) }
        };
        let delivery = DispatchDelivery {
            abi: core::marker::PhantomData,
            counts: DispatchCounts::default(),
        };
        #[cfg(feature = "connectivity")]
        let watchers = {
            let mut place = alloc::boxed::Box::<super::super::FacePlane<wz_capi_port::PortCallbacks>>::new_uninit();
            // SAFETY: the box's place is valid for writes of a plane, which stays there.
            unsafe {
                super::super::FacePlane::<wz_capi_port::PortCallbacks>::init_at(
                    core::ptr::NonNull::from(&mut *place).cast(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                    wz_session_core::face_plane::SeatCells::none(),
                )
            };
            let at = core::ptr::NonNull::from(alloc::boxed::Box::leak(place))
                .cast::<super::super::FacePlane<wz_capi_port::PortCallbacks>>();
            // SAFETY: `init_at` wrote a whole plane, in a box that is leaked, unmoved, and this
            // owner is its one owner.
            let plane = unsafe { wz_session_core::placed::Placed::written_at(at, |_| {}) };
            // The queue of the changes of every cell of the session's faces, on the heap.
            assert!(
                plane.room_for(super::super::told::cells(
                    crate::arena::MAX_FACE_SETS,
                    crate::arena::GROUP_FACES
                )),
                "the heap has room for the faces' cells"
            );
            plane
        };
        SessionState {
            engine: (),
            faces,
            decl_watches: watches_beside(&delivery),
            app,
            departed,
            #[cfg(feature = "connectivity")]
            watchers,
            #[cfg(not(feature = "connectivity"))]
            watchers: (),
            delivery,
            entities: (),
            keys,
            local_requests: (),
            matching: wz_session_core::session_state::MatchingRead::default(),
            replay_pacing: None,
            #[cfg(feature = "queryable")]
            plane,
            #[cfg(not(feature = "queryable"))]
            plane: (),
            holds: (),
        }
    }

    /// The places of a test's table of `places` faces where the build's one row lies inline in the
    /// engine: a row of its own for each, leaked.
    #[cfg(not(any(feature = "listen", feature = "group")))]
    pub(in crate::engine) fn no_link_rows(places: usize) -> FacePlaceStore<LinklessParts> {
        let mut rows = Vec::with_capacity(places);
        rows.resize_with(places, MaybeUninit::<PeerRow<LinklessParts>>::zeroed);
        let rows: &'static mut [MaybeUninit<PeerRow<LinklessParts>>] = rows.leak();
        // SAFETY: the rows are leaked, so they stay where they are; only the table reaches them.
        unsafe {
            PeerRow::locked_places(
                NonNull::from(rows).cast(),
                core::mem::size_of::<PeerRow<LinklessParts>>(),
                places,
            )
        }
    }

    /// Face `id` at the free place `at` of `state`'s table of faces, its row made by `state`'s sets,
    /// held to `limits`, as the engine makes a face's: the key it is found by. Read by the lent
    /// registry's tests.
    #[cfg(any(
        wz_face_spans,
        all(feature = "std", feature = "liveliness", feature = "listen")
    ))]
    pub(in crate::engine) fn put_in(
        state: &mut super::super::SessionState<LinklessParts, wz_capi_port::PortCallbacks>,
        at: usize,
        id: FaceId,
        limits: &SessionLimits,
    ) -> HeldFace {
        let (kind, role) = if id == DIAL_FACE {
            (FaceKind::Dial, LinkRole::Dial)
        } else {
            (FaceKind::Taken, LinkRole::Taken)
        };
        // SAFETY: `make_place` writes the place whole, the row's set columns by the sets' maker.
        let made = unsafe {
            state.faces.take(at, kind, |place, sets| {
                make_place(
                    place,
                    HeldFace::new(at, id),
                    (TIMES, role, 0),
                    wz_session_core::link_restriction::FaceLink::UNNAMED,
                    true,
                    |row| sets.make_set(row, limits),
                );
            })
        };
        assert!(made.is_some(), "a free place");
        HeldFace::new(at, id)
    }

    /// Face `id` at the first free place of `state`'s table of faces: `None` past every place.
    #[cfg(any(
        all(wz_face_spans, any(feature = "listen", feature = "group")),
        all(feature = "std", feature = "liveliness", feature = "listen")
    ))]
    pub(in crate::engine) fn add_in(
        state: &mut super::super::SessionState<LinklessParts, wz_capi_port::PortCallbacks>,
        id: FaceId,
        limits: &SessionLimits,
    ) -> Option<HeldFace> {
        let at = (0..state.faces.places()).find(|at| state.faces.kind(*at).is_none())?;
        Some(put_in(state, at, id, limits))
    }

    /// The face `face` names goes from `state`'s table of faces, as the engine takes a face out
    /// that is owed nothing: its place with its row.
    #[cfg(all(wz_face_spans, any(feature = "listen", feature = "group")))]
    pub(in crate::engine) fn remove_in(
        state: &mut super::super::SessionState<LinklessParts, wz_capi_port::PortCallbacks>,
        face: HeldFace,
    ) {
        state.departed.remove_face(&MatchingRead::default(), face);
        // The dial role's place is kept by the table itself (`FaceTable::let_go`).
        state.faces.let_go(face.at());
    }

    /// The face `face` names goes from `state`'s table of faces as the engine takes out a face
    /// still owed (`EngineHalf::keep_departed`): its place kept, departed, with its set.
    #[cfg(all(feature = "std", feature = "liveliness", feature = "listen"))]
    pub(in crate::engine) fn depart_in(
        state: &mut super::super::SessionState<LinklessParts, wz_capi_port::PortCallbacks>,
        face: HeldFace,
    ) {
        let owed = state.faces.get(face.at()).is_some_and(super::place_is_owed);
        assert!(owed, "a face still owed keeps its place");
        state.departed.remove_face(&MatchingRead::default(), face);
        if let Some(place) = state.faces.get_mut(face.at()) {
            place.told.departed = true;
        }
    }

    /// Let go of the place at `at` of `state`'s table of faces, with its set, where it is a
    /// departed face's owed nothing (`EngineHalf::let_go_if_spent`): whether it was.
    #[cfg(all(feature = "std", feature = "liveliness", feature = "listen"))]
    pub(in crate::engine) fn let_go_if_spent_in(
        state: &mut super::super::SessionState<LinklessParts, wz_capi_port::PortCallbacks>,
        at: usize,
    ) -> bool {
        let spent = state.faces.get(at).is_some_and(super::place_is_spent);
        if spent {
            state.faces.let_go(at);
        }
        spent
    }

    /// The row of face `id`, which `faces` holds.
    #[cfg(any(
        all(wz_face_spans, any(feature = "listen", feature = "group")),
        all(feature = "std", feature = "liveliness", feature = "listen")
    ))]
    pub(in crate::engine) fn row_in(
        faces: &mut FaceTable<LinklessParts>,
        id: FaceId,
    ) -> &mut FaceRow {
        let held = faces.held(id);
        faces.set_mut(held).expect("the table holds the face")
    }

    /// See the module documentation. Dropped before the registry whose sets it holds.
    pub(in crate::engine) struct TestFaces {
        ids: Vec<Option<FaceId>>,
        sets: Vec<MaybeUninit<RowHold>>,
        /// What each set's tables are held to.
        limits: SessionLimits,
    }

    impl TestFaces {
        /// The table of `made`'s places, the dial role's face at the first, its set made there,
        /// each set held to `limits`.
        pub(in crate::engine) fn with_dial(made: &mut Sets, limits: &SessionLimits) -> Self {
            let places = made.face_places();
            let mut ids = Vec::with_capacity(places);
            ids.resize(places, None);
            let mut sets = Vec::with_capacity(places);
            sets.resize_with(places, MaybeUninit::uninit);
            let mut faces = Self {
                ids,
                sets,
                limits: *limits,
            };
            faces.put(made, 0, DIAL_FACE);
            faces
        }

        /// Face `id` at the free place `at`, its set made there by `made`: the key it is found
        /// by.
        pub(in crate::engine) fn put(
            &mut self,
            made: &mut Sets,
            at: usize,
            id: FaceId,
        ) -> HeldFace {
            assert!(self.ids[at].is_none(), "a free place");
            made.make_set(&mut self.sets[at], &self.limits);
            self.ids[at] = Some(id);
            HeldFace::new(at, id)
        }

        /// Face `id` at the first free place, as the engine takes a face: `None` past every
        /// place.
        #[cfg(any(feature = "listen", feature = "group"))]
        pub(in crate::engine) fn add(&mut self, made: &mut Sets, id: FaceId) -> Option<HeldFace> {
            let at = self.ids.iter().position(Option::is_none)?;
            Some(self.put(made, at, id))
        }

        /// The face `face` names goes, as the engine takes a face out that is owed nothing: the
        /// face's record with its set.
        #[cfg(any(feature = "listen", feature = "group"))]
        pub(in crate::engine) fn remove(&mut self, departed: &mut Departed, face: HeldFace) {
            departed.remove_face(&MatchingRead::default(), face);
            if face.at() != 0 && self.ids.get(face.at()) == Some(&Some(face.id())) {
                self.ids[face.at()] = None;
                // SAFETY: the place held a whole set, released once, here.
                unsafe { self.sets[face.at()].assume_init_drop() };
            }
        }

        /// The set of face `id`, which the table holds.
        pub(in crate::engine) fn of(&mut self, id: FaceId) -> &mut FaceRow {
            let held = self.held(id);
            self.set_mut(held).expect("the table holds the face")
        }
    }

    impl Drop for TestFaces {
        fn drop(&mut self) {
            for (id, set) in self.ids.iter().zip(self.sets.iter_mut()) {
                if id.is_some() {
                    // SAFETY: a held place holds a whole set, released once, here.
                    unsafe { set.assume_init_drop() };
                }
            }
        }
    }

    /// The sets of the places beside a split one.
    #[cfg(wz_counts_others)]
    struct Beside<'a> {
        ids: [&'a [Option<FaceId>]; 2],
        sets: [&'a [MaybeUninit<RowHold>]; 2],
    }

    #[cfg(wz_counts_others)]
    impl Beside<'_> {
        fn any(&self, mut holds: HoldsFace<'_>) -> bool {
            self.ids.iter().zip(self.sets.iter()).any(|(ids, sets)| {
                ids.iter().zip(sets.iter()).any(|(id, set)| {
                    // SAFETY: a held place holds a whole set.
                    id.is_some() && holds.call(unsafe { set.assume_init_ref() })
                })
            })
        }
    }

    impl FaceSets for TestFaces {
        #[cfg(wz_face_set_reads)]
        fn set(&self, face: HeldFace) -> Option<&FaceRow> {
            let held = self.ids.get(face.at())? == &Some(face.id());
            // SAFETY: a held place holds a whole set.
            held.then(|| unsafe { &**self.sets[face.at()].assume_init_ref() })
        }

        fn set_mut(&mut self, face: HeldFace) -> Option<&mut FaceRow> {
            let held = self.ids.get(face.at())? == &Some(face.id());
            // SAFETY: a held place holds a whole set.
            held.then(|| unsafe { &mut **self.sets[face.at()].assume_init_mut() })
        }

        // No catch-up of a watch reads these faces.
        #[cfg(feature = "declarations-synced-event")]
        fn keep_synced(&mut self, _: HeldFace, _: u32) {}

        fn split_with(
            &mut self,
            face: HeldFace,
            with: impl FnOnce(&mut FaceRow, OtherFaces<'_>),
        ) -> bool {
            if self.ids.get(face.at()) != Some(&Some(face.id())) {
                return false;
            }
            #[cfg(wz_counts_others)]
            let (set, beside) = {
                let (before, rest) = self.sets.split_at_mut(face.at());
                let Some((set, after)) = rest.split_first_mut() else {
                    return false;
                };
                let beside = Beside {
                    ids: [&self.ids[..face.at()], &self.ids[face.at() + 1..]],
                    sets: [&*before, &*after],
                };
                (set, move |holds: HoldsFace<'_>| beside.any(holds))
            };
            #[cfg(wz_counts_others)]
            let others = Others(OtherSets::new(&beside));
            #[cfg(not(wz_counts_others))]
            let (set, others) = match self.sets.get_mut(face.at()) {
                Some(set) => (set, NoOtherPeers),
                None => return false,
            };
            // SAFETY: a held place holds a whole set.
            with(unsafe { set.assume_init_mut() }, others);
            true
        }

        fn held(&self, id: FaceId) -> HeldFace {
            let at = self.ids.iter().position(|held| *held == Some(id));
            HeldFace::new(at.unwrap_or(usize::MAX), id)
        }

        #[cfg(wz_walks_face_sets)]
        fn each(&self, mut each: OnFace<'_>) {
            for (at, (id, set)) in self.ids.iter().zip(self.sets.iter()).enumerate() {
                if id.is_some() {
                    // SAFETY: a held place holds a whole set.
                    each.call(at, unsafe { set.assume_init_ref() });
                }
            }
        }

        fn any_declares(
            &self,
            plane: Plane,
            keyexpr: &str,
            rule: KeyRule,
            equals: FaceMarks,
        ) -> bool {
            (0..self.ids.len())
                .filter(|&at| self.ids[at].is_some())
                .any(|at| {
                    // SAFETY: a held place holds a whole set.
                    let face: &FaceRow = unsafe { self.sets[at].assume_init_ref() };
                    super::face_declares(face, plane, keyexpr, super::rule_at(at, rule, equals))
                })
        }

        fn any_untold(
            &self,
            links: wz_session_core::link_restriction::RowLinks,
            told_all: ToldAll,
            asked: impl Fn(usize) -> bool,
        ) -> bool {
            let places = self.ids.iter().zip(self.sets.iter()).enumerate();
            places
                .filter(|(_, (id, _))| id.is_some())
                .any(|(at, (_, set))| {
                    // SAFETY: a held place holds a whole set.
                    let face: &FaceRow = unsafe { set.assume_init_ref() };
                    links.admits(crate::engine::link_sets::face_link(face))
                        && !super::face_told_all(face, at, told_all)
                        && asked(at)
                })
        }

        /// The sets a test lays out are of no link.
        #[cfg(feature = "link-write-filter")]
        fn any_unfiltered(
            &self,
            _: wz_session_core::link_restriction::RowLinks,
            _: impl Fn(usize) -> bool,
        ) -> bool {
            false
        }

        /// The sets a test lays out name no node.
        #[cfg(all(feature = "liveliness", wz_counts_others))]
        fn said_token(&self, token: (usize, u64)) -> super::SaidToken {
            super::SaidToken { token, node: None }
        }

        #[cfg(all(feature = "liveliness", wz_counts_others))]
        fn token_beside(&self, _: &super::SaidToken, _: (usize, Option<u64>)) -> Option<u64> {
            None
        }

        #[cfg(all(feature = "group", feature = "query"))]
        fn tag_beside(&self, _: usize, _: u64, _: Option<u64>) -> Option<u64> {
            None
        }

        #[cfg(feature = "liveliness")]
        fn next_standing(&self, from: usize) -> Option<(usize, &FaceRow)> {
            (from..self.ids.len()).find_map(|at| {
                self.ids[at]?;
                // SAFETY: a held place holds a whole set.
                Some((at, &**unsafe { self.sets[at].assume_init_ref() }))
            })
        }

        #[cfg(feature = "liveliness")]
        fn any_tokens(&self, links: wz_session_core::link_restriction::RowLinks) -> bool {
            self.ids.iter().zip(self.sets.iter()).any(|(id, set)| {
                // SAFETY: a held place holds a whole set.
                id.is_some() && super::face_holds_tokens(unsafe { set.assume_init_ref() }, links)
            })
        }

        #[cfg(feature = "liveliness")]
        fn retracting(&self) -> bool {
            self.ids.iter().zip(self.sets.iter()).any(|(id, set)| {
                // SAFETY: a held place holds a whole set.
                id.is_some() && unsafe { set.assume_init_ref() }.retracting
            })
        }

        #[cfg(feature = "liveliness")]
        fn each_retracting(&mut self, mut each: OnRetracting<'_>) {
            for (at, (id, set)) in self.ids.iter().zip(self.sets.iter_mut()).enumerate() {
                if id.is_none() {
                    continue;
                }
                // SAFETY: a held place holds a whole set.
                let set = unsafe { set.assume_init_mut() };
                if set.retracting && !each.call(at, set) {
                    return;
                }
            }
        }
    }
}

#[cfg(all(test, feature = "liveliness"))]
mod token_room_tests {
    use super::TokenRoom;
    use wz_session_core::wireexpr_resolve::KeyexprRow;

    /// The room a peer's token is lent in holds the text of one key: the token answers a get or is news
    /// for the subscribers, never both, and the room stands on the stack of every Declare's hand. Turned
    /// red by a second key beside the news's (`TokenRoom`).
    #[test]
    fn a_tokens_room_holds_one_key() {
        let key = core::mem::size_of::<KeyexprRow>();
        let room = core::mem::size_of::<TokenRoom>();
        assert!(
            (key..2 * key).contains(&room),
            "a room of {room} bytes for keys of {key}"
        );
    }
}

// A get's legs are its row's column, read by place: each place of the face table, the session's
// own queryables one place past them, and the member Finals of each group the session joins.
#[cfg(all(test, feature = "query"))]
mod leg_tests {
    use super::*;
    use wz_session_core::get_legs::{LegColumn, LegOwes};

    /// The column has a bit for every place of the face table and, with `local-queryable` or
    /// `liveliness-to-self` with `liveliness-get`, the session's own one past them, and, in the
    /// router role, the router's one past those, in a build whose columns ask again, the links' that
    /// had no room, and, in a build that joins groups, the get's own issue's one past those, and none
    /// past these. Turned red by a column width
    /// read off the face table alone (`GetColumn`), which would refuse the leg on the session's own
    /// queryables or tokens, or on the router.
    #[test]
    fn the_column_holds_every_face_place_and_the_own_queryables_alone() {
        let mut owed = GetColumn::NONE;
        for at in 0..LEG_PLACES {
            assert_eq!(owed.owe(at, LegOwes::Final), Some(1), "face place {at}");
        }
        #[cfg(any(feature = "local-queryable", wz_own_snapshot))]
        assert_eq!(
            owed.owe(LOCAL_PLACE, LegOwes::Final),
            Some(1),
            "the session itself"
        );
        #[cfg(feature = "router")]
        assert_eq!(
            owed.owe(ROUTER_PLACE, LegOwes::Final),
            Some(1),
            "the router the engine owns"
        );
        #[cfg(any(feature = "group", wz_issue_waits))]
        assert_eq!(
            owed.owe(ISSUE_PLACE, LegOwes::Final),
            Some(1),
            "the issue itself"
        );
        let past = LEG_PLACES
            + usize::from(cfg!(any(feature = "local-queryable", wz_own_snapshot)))
            + usize::from(cfg!(feature = "router"))
            + usize::from(cfg!(any(feature = "group", wz_issue_waits)));
        assert!(
            past >= LEG_FACES && !owed.owes(past),
            "CONTROL: nothing is owed past the column's places"
        );
    }

    /// The column counts the Finals of as many groups as the session joins at most, each by its
    /// place, and refuses a group past its words (`GROUP_WORDS`) with nothing changed.
    /// Turned red by a column of fewer group counts than the groups a session joins, or by a
    /// refused group that clears or takes another group's count.
    #[test]
    fn a_group_past_the_joined_bound_is_refused_and_the_others_keep_their_counts() {
        let mut owed = GetColumn::NONE;
        let groups = GROUP_WORDS;
        assert!(
            (crate::arena::GROUP_FACES..).contains(&groups),
            "every group joined"
        );
        for group in 0..groups {
            assert_eq!(
                owed.owe(group, LegOwes::Members(2)),
                Some(2),
                "group {group}"
            );
        }
        assert_eq!(
            owed.owe(groups, LegOwes::Members(1)),
            None,
            "a group past the bound"
        );
        assert!(!owed.owes(groups), "a refused group sets no bit");
        for group in 0..groups {
            assert_eq!(owed.group_finals(group), 2, "group {group} keeps its count");
        }
    }
}

// The registry's own tests build it from an arena, as a build that lays its arena out at the open
// does; a build of the region's form is held by the region's tests (`crate::tests::region`). Each
// test builds the registry of the build under test, so those of faces beside the dial role's are
// built where the build takes such faces (`listen`, `group`).
#[cfg(all(test, wz_face_spans))]
mod tests {
    //! Each face's set is built over its place's zero bytes as the face is made, its peer's rows in
    //! the session's pools: the session takes no memory but its arena.
    #[cfg(any(feature = "listen", feature = "group"))]
    use super::test_faces::{add_in, remove_in, row_in};
    #[cfg(all(feature = "std", feature = "liveliness", feature = "listen"))]
    use super::test_faces::{depart_in, let_go_if_spent_in};
    use super::test_faces::{put_in, TestFaces};
    use super::*;
    use crate::arena::{AllocatorMemory, AnyMemory, SessionArena};
    use wz_session_core::peer_tables::{PeerPoolRows, PeerRows};

    /// Without the declaration watches the observers this engine may hold are none: the lists'
    /// sink has no value, so a list holds nothing to drop and frees nothing. Turned red by boxed
    /// sinks chosen for a build that installs none.
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    #[test]
    fn without_the_watches_an_observer_list_holds_nothing_to_drop() {
        assert!(!core::mem::needs_drop::<
            <CoopSinks<wz_capi_port::PortCallbacks> as ObserverSinks>::Declared,
        >());
        assert!(!core::mem::needs_drop::<
            <CoopSinks<wz_capi_port::PortCallbacks> as ObserverSinks>::Undeclared,
        >());
    }

    /// A build that asks no query keeps no leg of a get for a face: what the fan of a face reads of
    /// the session's gets is of no size and holds nothing to drop. Turned red by a view of legs
    /// chosen for such a build.
    #[cfg(not(feature = "query"))]
    #[test]
    fn without_query_a_face_keeps_no_table_of_gets() {
        assert_eq!(core::mem::size_of::<FaceAsks>(), 0);
        assert!(!core::mem::needs_drop::<FaceAsks>());
    }

    /// A session's state, its parts lent their tables from `arena` and its keys kept in the key
    /// arena lent from it, and that arena: the state first, so its tables go before the memory they
    /// lie in. Where the tables lie in a region, its block last: the state's handles let go of
    /// what lies in it first.
    struct Held {
        state: super::super::SessionState<LinklessParts, wz_capi_port::PortCallbacks>,
        arena: SessionArena,
        _block: RegionMemory,
    }

    /// A zeroed region of a session whose engine keeps no record beside a face's row, given back
    /// when dropped.
    struct RegionMemory(
        NonNull<crate::region::StateRegion<LinklessParts, wz_capi_port::PortCallbacks>>,
    );

    impl RegionMemory {
        fn zeroed() -> Self {
            let layout = core::alloc::Layout::new::<
                crate::region::StateRegion<LinklessParts, wz_capi_port::PortCallbacks>,
            >();
            // SAFETY: the layout is of a type of some bytes.
            let at = unsafe { alloc::alloc::alloc_zeroed(layout) };
            Self(NonNull::new(at.cast()).expect("the test allocator answers"))
        }
    }

    impl Drop for RegionMemory {
        fn drop(&mut self) {
            // SAFETY: the region is dropped once, in place (its handles' fields are `MaybeUninit`s
            // the drop leaves to the handles, dropped before it), then the block goes back with
            // the layout it was given with.
            unsafe {
                core::ptr::drop_in_place(self.0.as_ptr());
                alloc::alloc::dealloc(
                    self.0.as_ptr().cast::<u8>(),
                    core::alloc::Layout::new::<
                        crate::region::StateRegion<LinklessParts, wz_capi_port::PortCallbacks>,
                    >(),
                );
            }
        }
    }

    /// A registry whose arena lends the tables of `faces` faces, one row of each table, and pools
    /// of sixteen rows of each kind.
    fn held(faces: usize) -> Held {
        held_with(
            faces,
            PeerPoolRows {
                aliases: 16,
                shared_aliases: 0,
                remote_decls: 16,
                shared_decls: 0,
                interests: 16,
                shared_interests: 0,
            },
        )
    }

    /// A registry whose arena lends the tables of `faces` faces, one row of each table, and the
    /// pools `pools` states, which a registry of more than one face shares.
    fn held_with(faces: usize, pools: PeerPoolRows) -> Held {
        try_held_as(faces, pools, observer_rows()).expect("the arena has the rows")
    }

    /// The session's state [`held_with`] opens where its tables lie in a region: the application's
    /// half in the region's head, bound to `rows`, and, lent from an arena after it,
    /// the pools and a span for each place's set, as the engine's open lends them; or why the open
    /// refused it.
    fn try_held_as(
        faces: usize,
        pools: PeerPoolRows,
        rows: wz_session_core::session_tables::TableRows,
    ) -> Result<Held, LendRefused> {
        let limits = SessionLimits::defaults();
        let block = RegionMemory::zeroed();
        // The rows of the application's half and the keys take what the build's limits say; the
        // tables of a few faces, one row of each, fit the rest.
        let room = (1 << 20)
            + placed::app_row_bytes::<wz_capi_port::PortCallbacks>()
            + limits.key_arena_bytes();
        let mut arena = SessionArena::of_bytes(room, AnyMemory::of(&AllocatorMemory))
            .expect("the host has the memory");
        let peers = test_peers(faces, pools);
        // SAFETY: the block is a zeroed region this test alone reaches, which stands until after
        // the state, whose handles let go of what lies in it first (`Held`).
        let state = unsafe {
            let app_rows = arena
                .arena_mut()
                .lend_span(Some(placed::app_row_bytes::<wz_capi_port::PortCallbacks>()))?;
            let blocks = arena
                .arena_mut()
                .lend_span(Some(limits.key_arena_bytes()))?;
            let keys = crate::region::StateRegion::place(block.0, &limits, app_rows, blocks);
            let registry = crate::region::StateRegion::registry_at(block.0);
            lend_peer_pools(arena.arena_mut(), keys, peers.pools, faces == 1)?;
            let sets = Sets::reserved(
                arena.arena_mut(),
                keys,
                &peers,
                core::mem::size_of::<PeerRow<LinklessParts>>(),
            )?;
            let app = placed::RegistryRegion::bind(registry, &limits, &rows);
            let mut table = MaybeUninit::<FaceTable<LinklessParts>>::uninit();
            let places = sets.row_places();
            sets.write_face_table(
                NonNull::from(&mut table).cast::<FaceTable<LinklessParts>>(),
                places,
            );
            super::test_faces::state_of(app, Departed::default(), table.assume_init(), keys)
        };
        Ok(Held {
            state,
            arena,
            _block: block,
        })
    }

    /// The application's rows a test's registry is lent: a row for a liveliness subscriber, which
    /// the tests of retractions declare.
    fn observer_rows() -> wz_session_core::session_tables::TableRows {
        wz_session_core::session_tables::TableRows {
            liveliness_subscribers: 1,
            ..Default::default()
        }
    }

    /// The rows of the tables of each of `faces` faces a test's registry is lent, and its pools:
    /// one of each table.
    fn test_peers(faces: usize, pools: PeerPoolRows) -> FacePeers {
        FacePeers {
            rows: PeerRows { finals: 1 },
            tables: faces,
            pools,
            dial: true,
        }
    }

    /// A face's set is lent no row of `Final`s: its peer's queries owe theirs in the rows of the
    /// queryables' plane (`query::FinalHolds`), so its stage has no room.
    fn holds_no_final(face: &mut FaceRow) {
        assert!(
            !face.peer.finals.has_room(),
            "no Final is staged in a face's tables"
        );
    }

    /// Declare a subscriber `sub` on `key` in `set`, a face's set, as its peer's declaration is
    /// dispatched against the application's half `app`.
    #[cfg(feature = "declare")]
    fn declare_on(
        app: &mut App<wz_capi_port::PortCallbacks>,
        set: &mut FaceRow,
        sub: u64,
        key: &str,
    ) {
        use wz_session_core_test_support as fx;

        let peer = &mut set.peer;
        let declare = fx::stamped(fx::declare(fx::decl_subscriber(sub, 0, Some(key))));
        let views = peer.views_mut();
        app.remote_subscribers.dispatch_declare(
            views.remote.into_subscribers(),
            &declare.body,
            views.subscribers.shared().mapping_spaces(),
        );
    }

    /// The dial role's face's set is built where its record lies, of no row of its own: its peer's
    /// tables hold no Final, its queries owing theirs in the queryables' plane. Turned red by a set
    /// lent a stage of Finals again.
    #[test]
    fn the_dial_faces_set_holds_no_row_of_its_own() {
        let pools = PeerPoolRows {
            aliases: 16,
            shared_aliases: 0,
            remote_decls: 16,
            shared_decls: 0,
            interests: 16,
            shared_interests: 0,
        };
        let mut held = held_with(1, pools);
        let mut faces =
            TestFaces::with_dial(held.state.faces.maker_mut(), &SessionLimits::defaults());
        holds_no_final(faces.of(DIAL_FACE));
        drop(faces);
    }

    /// What builds each face's set lies where the state's sets' part holds it: as many places as
    /// the plan counts sets, side by side from the first, one place's bytes apart, and a face taken
    /// at the last place lies at that place. Turned red by a part that keeps another count of
    /// places than the plan's, or a place that lies apart from the run (`SetSource::reserved`).
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn the_sets_part_holds_a_place_for_each_set_the_plan_counts() {
        let pools = PeerPoolRows {
            aliases: 16,
            shared_aliases: 0,
            remote_decls: 16,
            shared_decls: 0,
            interests: 16,
            shared_interests: 0,
        };
        let stride =
            Arena::span(core::mem::size_of::<PeerRow<LinklessParts>>()).expect("a row has bytes");
        let mut held = held_with(3, pools);
        let peers = test_peers(3, pools);
        let places = held.state.faces.maker().face_places();
        assert_eq!(places, peers.tables, "the plan's places");
        let (first, between, count) = held.state.faces.maker().source.places_at();
        assert_eq!((between, count), (stride, places));
        let last = places - 1;
        let face = put_in(&mut held.state, last, 5, &SessionLimits::defaults());
        assert_eq!(face.at(), last, "CONTROL: the last place");
        let place = held.state.faces.get(last).expect("the place is held")
            as *const FacePlace<LinklessParts> as usize;
        let row = first
            .as_ptr()
            .wrapping_add(last * stride)
            .cast::<PeerRow<LinklessParts>>();
        // SAFETY: the row lies in the run; nothing is read.
        let locked = unsafe { PeerRow::locked_at(row) } as usize;
        assert_eq!(
            place, locked,
            "the last place is its row's locked part in the run"
        );
        holds_no_final(row_in(&mut held.state.faces, 5));
    }

    /// A face's set takes the keys of what its peer declares in the session's key arena, and gives
    /// them back with the face's record. The CONTROL is the key the subscriber holds before the
    /// faces go. Turned red by a record whose set is not released as it goes (`let_go_set`).
    #[cfg(feature = "declare")]
    #[test]
    fn a_faces_record_gives_back_the_keys_its_set_held() {
        let mut held = held(1);
        let mut faces =
            TestFaces::with_dial(held.state.faces.maker_mut(), &SessionLimits::defaults());
        declare_on(
            &mut held.state.app,
            faces.of(DIAL_FACE),
            1,
            "demo/dropped/face",
        );
        assert!(
            held.state.keys.counts().used > 0,
            "CONTROL: the face's subscriber keeps its key in the session's key arena"
        );
        drop(faces);
        assert_eq!(
            held.state.keys.counts().used,
            0,
            "the face's key went with its record"
        );
    }

    /// Faces that come take nothing more of the session's arena, and a face that takes a place
    /// after another went is built a set there again. Turned red by sets lent from the arena as
    /// faces come (the high-water mark moves), or a place a face that went does not give back.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn faces_that_come_take_nothing_more_of_the_arena() {
        let pools = PeerPoolRows {
            aliases: 16,
            shared_aliases: 0,
            remote_decls: 16,
            shared_decls: 0,
            interests: 16,
            shared_interests: 0,
        };
        let mut held = held_with(3, pools);
        let mut faces =
            TestFaces::with_dial(held.state.faces.maker_mut(), &SessionLimits::defaults());
        let lent = held.arena.arena_mut().high_water();
        let late = faces.put(held.state.faces.maker_mut(), 2, 6);
        let early = faces.put(held.state.faces.maker_mut(), 1, 5);
        assert_eq!(
            held.arena.arena_mut().high_water(),
            lent,
            "faces that come take nothing more of the arena"
        );
        for id in [DIAL_FACE, 5, 6] {
            holds_no_final(faces.of(id));
        }
        faces.remove(&mut held.state.departed, early);
        let next = faces
            .add(held.state.faces.maker_mut(), 7)
            .expect("the place the face left");
        assert_eq!(next.at(), 1, "the first free place");
        holds_no_final(faces.of(7));
        assert!(
            faces.add(held.state.faces.maker_mut(), 8).is_none(),
            "every place held"
        );
        faces.remove(&mut held.state.departed, late);
        drop(faces);
    }

    /// Every face keeps the keys of what its peer declares in the session's key arena and its rows
    /// in the session's pools, and a face that goes gives back exactly its rows. A subscriber each
    /// face's peer declares is held and matched, its key a block of the one arena, nothing refused.
    /// Each face's key is a text of its own: the arena keeps one block for each text, whichever
    /// faces declare it, so a text another face's peer declared takes no block of its own.
    /// Turned red by a set whose key arena names no pool of the session's, by a face
    /// whose rows stay in the pool after it went, or by a key text kept twice in the arena.
    #[cfg(wz_counts_others)]
    #[test]
    fn every_face_keeps_what_its_peer_declares_and_gives_back_its_rows_as_it_goes() {
        use wz_session_core::key_arena::block_bytes;

        let mut held = held(3);
        let mut faces =
            TestFaces::with_dial(held.state.faces.maker_mut(), &SessionLimits::defaults());
        let five = faces
            .add(held.state.faces.maker_mut(), 5)
            .expect("a free place");
        faces
            .add(held.state.faces.maker_mut(), 6)
            .expect("a free place");
        let keys = [
            (DIAL_FACE, "demo/declared/a"),
            (5, "demo/declared/b"),
            (6, "demo/declared/c"),
        ];
        let block = block_bytes(keys[0].1.len()).expect("a short key");
        for (held_before, (id, key)) in keys.into_iter().enumerate() {
            declare_on(&mut held.state.app, faces.of(id), 1, key);
            let peer = &faces.of(id).peer;
            assert!(
                peer.remote_subscribers().has_matching(key),
                "face {id}: its peer's subscriber is held"
            );
            assert_eq!(peer.remote_subscribers().refusals(), 0, "face {id}");
            assert_eq!(
                held.state.keys.counts().used,
                (held_before + 1) * block,
                "face {id}: its key is a block of the session's key arena"
            );
        }
        let used = |made: &Sets| {
            made.source
                .pool_counts()
                .expect("shared pools")
                .declarations
                .used
        };
        assert_eq!(
            used(held.state.faces.maker()),
            3,
            "CONTROL: a row for each face's subscriber"
        );
        faces.remove(&mut held.state.departed, five);
        assert_eq!(
            used(held.state.faces.maker()),
            2,
            "the face that went gave back its row alone"
        );
        assert_eq!(
            held.state.keys.counts().used,
            2 * block,
            "the face that went gave back the block of its key alone"
        );
        declare_on(&mut held.state.app, faces.of(6), 2, keys[0].1);
        assert!(faces
            .of(6)
            .peer
            .remote_subscribers()
            .has_matching(keys[0].1));
        assert_eq!(
            held.state.keys.counts().used,
            2 * block,
            "a key text another face's peer declared takes no block of its own"
        );
        drop(faces);
        assert_eq!(used(held.state.faces.maker()), 0);
    }

    /// The peer of face `id` of `state` declares its token `token` on `demo/{id}/{token}`, after
    /// `given`, the last entity id handed out.
    #[cfg(all(feature = "std", feature = "liveliness", feature = "listen"))]
    fn token_in(
        state: &mut super::super::SessionState<LinklessParts, wz_capi_port::PortCallbacks>,
        id: FaceId,
        token: u64,
        given: wz_session_core::wire_id::EntityId,
    ) {
        token_on(state, id, token, &std::format!("demo/{id}/{token}"), given);
    }

    /// `token_in` on `key`.
    #[cfg(all(feature = "std", feature = "liveliness", feature = "listen"))]
    fn token_on(
        state: &mut super::super::SessionState<LinklessParts, wz_capi_port::PortCallbacks>,
        id: FaceId,
        token: u64,
        key: &str,
        given: wz_session_core::wire_id::EntityId,
    ) {
        use wz_session_core_test_support as fx;

        let declare = fx::stamped(fx::declare(fx::decl_token(token, 0, Some(key))));
        let wz_session_core::peer_tables::PeerTablesMut {
            subscribers: aliases,
            remote,
            ..
        } = row_in(&mut state.faces, id).peer.views_mut();
        let mut news = wz_session_core::declare::liveliness_subscriber::TokenNews::default();
        news.read_after(given);
        assert!(remote.into_tokens().take_token(
            &declare.body,
            aliases.into_shared().mapping_spaces(),
            false,
            &mut news,
        ));
    }

    /// The news of a lost link's token says whether anything else the session keeps holds its key:
    /// the token of another peer on it does, and once that one goes too its own is the last. Turned
    /// red by a count of the key's holders not read, or read once the row's own is let go of
    /// (`TokenNews::said_alone`).
    #[cfg(all(feature = "std", feature = "liveliness", feature = "listen"))]
    #[test]
    fn a_lost_tokens_news_says_whether_another_holds_its_key() {
        let limits = SessionLimits::defaults();
        let mut held = held(3);
        put_in(&mut held.state, 0, DIAL_FACE, &limits);
        for id in [5, 6] {
            add_in(&mut held.state, id, &limits).expect("a free place");
            token_on(&mut held.state, id, 1, "demo/both", 0);
        }
        token_on(&mut held.state, 5, 2, "demo/five", 0);
        for id in [5, 6] {
            held.state.departed.lose_tokens(&mut held.state.faces, id);
        }
        let mut news = wz_session_core::declare::liveliness_subscriber::TokenNews::default();
        let mut told = Vec::new();
        while held
            .state
            .departed
            .take_lost_token(&held.state.matching, &mut held.state.faces, &mut news)
            .is_some()
        {
            told.push((news.sample().keyexpr.to_owned(), news.said_alone()));
        }
        assert_eq!(
            told,
            [
                ("demo/both".to_owned(), false),
                ("demo/five".to_owned(), true),
                ("demo/both".to_owned(), true),
            ]
        );
    }

    /// A snapshot the session's own tokens answer too is handed each key once, the session's own
    /// first, and reads for its own tokens, and for each of a peer's that another says too, the rows on
    /// its key alone. Turned red by a walk that hands a key each time a token on it is read, by one that
    /// takes a peer's token for the only one on a key the session's own is on, and by one that reads
    /// every token again for each.
    #[cfg(all(wz_own_snapshot, feature = "std", feature = "listen"))]
    #[test]
    fn a_snapshot_reads_the_tokens_again_only_for_a_key_another_row_holds() {
        use wz_session_core::link_restriction::RowLinks;
        use wz_session_core::session_tables::{DeclaredRow, Going, KeyForm, TableRows};

        const PEERS: [FaceId; 2] = [5, 6];
        let limits = SessionLimits::defaults();
        let pools = PeerPoolRows {
            aliases: 16,
            shared_aliases: 0,
            remote_decls: 16,
            shared_decls: 0,
            interests: 16,
            shared_interests: 0,
        };
        let rows = TableRows {
            tokens: 2,
            ..observer_rows()
        };
        let mut held = try_held_as(3, pools, rows).expect("the arena has the rows");
        put_in(&mut held.state, 0, DIAL_FACE, &limits);
        let own = ["demo/own", "demo/5/1"].map(|key| {
            held.state
                .app
                .tables
                .declare_token(key, KeyForm::default())
                .map_err(|refused| refused.why)
                .expect("a row for the token")
                .handle
        });
        for id in PEERS {
            add_in(&mut held.state, id, &limits).expect("a free place");
            for token in [1, 2, 3] {
                token_in(&mut held.state, id, token, 0);
            }
            token_on(&mut held.state, id, 4, "demo/both", 0);
        }

        let known = KnownTokens {
            own: true,
            keys_once: true,
            ..KnownTokens::of_faces(AskedKey::new("demo/**"), RowLinks::ANY)
        };
        let (before, sought) = (TOKEN_ROWS_READ.get(), KEYS_SOUGHT.get());
        let keys = LentKeys::from(held.state.keys);
        let mut walk = KnownWalk::new();
        let mut read = Vec::new();
        while walk.step(&held.state.app, &held.state.faces, &keys, known) {
            read.push(walk.key().to_owned());
            assert!(read.len() <= 10, "it ends: {read:?}");
        }
        assert_eq!(
            read,
            [
                "demo/own",
                "demo/5/1",
                "demo/5/2",
                "demo/5/3",
                "demo/both",
                "demo/6/1",
                "demo/6/2",
                "demo/6/3",
            ]
        );
        // Each of the session's own once by the walk, and two rows for each of four tokens, on the two
        // keys that two rows say; of one alone on its key no row beside it is read.
        assert_eq!(TOKEN_ROWS_READ.get() - before, 2 + 8);
        assert_eq!(
            KEYS_SOUGHT.get(),
            sought,
            "each token's row names those on its key"
        );

        let row = DeclaredRow::of(own[1]);
        let mut gone = wz_session_core::session_tables::RowGone::of(row);
        let tables = &mut held.state.app.tables;
        assert_eq!(
            tables.undeclare(row, None, Going::Told, false, &mut gone),
            Some(Ok(())),
            "the token stood"
        );
        let before = TOKEN_ROWS_READ.get();
        let mut walk = KnownWalk::new();
        let mut read = 0;
        while walk.step(&held.state.app, &held.state.faces, &keys, known) {
            read += 1;
        }
        assert_eq!(read, 8, "its key is said by the peer alone");
        assert_eq!(
            TOKEN_ROWS_READ.get() - before,
            1 + 4,
            "the own one left, by the walk, and one key of two rows"
        );
    }

    /// A history lets go of the session between two tokens, and meanwhile a face may go and leave its
    /// place to one that comes, and the peer of a face that stays may declare another token: each
    /// token bound since the subscriber was declared reaches it as news. Wherever the history stands
    /// and whichever face goes, it reads each token its subscriber found standing once, but for
    /// those the face that went had left to read, and none bound since.
    ///
    /// Turned red by a walk that reads a token whenever it was bound
    /// (`RemoteTokens::next_known_token`), one that begins again at the first place where the face
    /// it stood at is gone, and one that reads the next face on from the token it read last of
    /// another.
    #[cfg(all(feature = "std", feature = "liveliness", feature = "listen"))]
    #[test]
    fn a_history_reads_each_token_that_stood_once_and_none_bound_since() {
        use wz_session_core::link_restriction::RowLinks;

        const STOOD: [FaceId; 3] = [5, 6, 7];
        const CAME: FaceId = 8;
        // The subscriber's id is the one after the last handed out as the tokens were bound.
        const FOUND: wz_session_core::wire_id::EntityId = 3;
        const SINCE: wz_session_core::wire_id::EntityId = FOUND + 1;
        let limits = SessionLimits::defaults();
        let owed: Vec<_> = STOOD
            .into_iter()
            .flat_map(|id| [3_u64, 9].map(|token| std::format!("demo/{id}/{token}")))
            .collect();
        for told in 0..=owed.len() {
            for gone in STOOD {
                let mut held = held(4);
                put_in(&mut held.state, 0, DIAL_FACE, &limits);
                for id in STOOD {
                    add_in(&mut held.state, id, &limits).expect("a free place");
                    // Declared out of the order they are read in.
                    for token in [9, 3] {
                        token_in(&mut held.state, id, token, FOUND);
                    }
                }
                let keys = LentKeys::from(held.state.keys);
                let mut walk = KnownWalk::new();
                let mut read = Vec::new();
                let known = KnownTokens {
                    given: FOUND,
                    ..KnownTokens::of_faces(AskedKey::new("demo/**"), RowLinks::ANY)
                };
                while read.len() < told
                    && walk.step(&held.state.app, &held.state.faces, &keys, known)
                {
                    read.push(walk.key().to_owned());
                }

                held.state.departed.lose_tokens(&mut held.state.faces, gone);
                let left = held.state.faces.held(gone);
                depart_in(&mut held.state, left);
                let mut news =
                    wz_session_core::declare::liveliness_subscriber::TokenNews::default();
                while held
                    .state
                    .departed
                    .take_lost_token(&held.state.matching, &mut held.state.faces, &mut news)
                    .is_some()
                {}
                assert!(let_go_if_spent_in(&mut held.state, left.at()));
                let came = add_in(&mut held.state, CAME, &limits).expect("the place left");
                assert_eq!(came.at(), left.at(), "CONTROL: it took the place left");
                // One a walk that stood past the first token would pass over, and one it would not.
                let stay = STOOD.into_iter().filter(|&id| id != gone);
                for id in stay.chain([CAME]) {
                    for token in [1, 12] {
                        token_in(&mut held.state, id, token, SINCE);
                    }
                }

                while walk.step(&held.state.app, &held.state.faces, &keys, known) {
                    read.push(walk.key().to_owned());
                    assert!(read.len() <= 2 * owed.len(), "it ends: {read:?}");
                }
                let of_gone = std::format!("demo/{gone}/");
                let expected: Vec<_> = owed
                    .iter()
                    .enumerate()
                    .filter(|(at, key)| *at < told || !key.starts_with(&of_gone))
                    .map(|(_, key)| key.clone())
                    .collect();
                assert_eq!(read, expected, "{told} told as face {gone} went");
            }
        }
    }

    /// A face that went before its lost link's tokens were retracted keeps its place, with its set
    /// and the tokens' rows in the session's pool, read by no lookup of the faces, and taken by no
    /// face that comes; the tokens are retracted from the places in their order, each face's in
    /// ascending id, and the place goes once it is owed nothing. The read takes them one at a time
    /// (`Departed::take_lost_token`), and the CONTROL is that the session still owes them once
    /// both faces went. Turned red by a set given back as its face goes rather than kept with its
    /// place (`EngineHalf::keep_departed`), by a retraction that skips a departed face's set
    /// (`FaceSets::each_retracting`), by a place let go of while its tokens are owed
    /// (`place_is_spent`), or by a retraction in another order, as one that looks past the id a token
    /// of another face had is.
    #[cfg(all(feature = "std", feature = "liveliness", feature = "listen"))]
    #[test]
    fn a_face_that_went_keeps_its_place_and_set_until_its_tokens_are_retracted() {
        use std::sync::{Arc, Mutex};
        use wz_capi_port::LivelinessSink;
        use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
        use wz_session_core::session_tables::KeyForm;

        let mut held = held(3);
        put_in(&mut held.state, 0, DIAL_FACE, &SessionLimits::defaults());
        let heard: Arc<Mutex<Vec<(String, u64)>>> = Arc::default();
        let into = Arc::clone(&heard);
        held.state
            .app
            .tables
            .declare_liveliness_subscriber(
                "demo/**",
                false,
                KeyForm::default(),
                crate::engine::LivelinessRow::<wz_capi_port::PortCallbacks>::new(
                    LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        if sample.kind == LivelinessSampleKind::Delete {
                            into.lock()
                                .unwrap()
                                .push((sample.keyexpr.to_owned(), sample.token_id));
                        }
                    }),
                ),
            )
            .map_err(|refused| refused.why)
            .expect("the subscriber is declared");
        for id in [5, 6] {
            add_in(&mut held.state, id, &SessionLimits::defaults()).expect("a free place");
        }
        for (id, tokens) in [(5, [3_u64, 1]), (6, [4, 2])] {
            for token in tokens {
                token_in(&mut held.state, id, token, 0);
            }
            assert_eq!(
                row_in(&mut held.state.faces, id).peer.tokens().count(),
                2,
                "face {id} holds its peer's tokens"
            );
        }
        let tokens_used = |made: &Sets| {
            made.source
                .pool_counts()
                .expect("shared pools")
                .declarations
                .used
        };
        let mut places = std::vec::Vec::new();
        for id in [5, 6] {
            held.state.departed.lose_tokens(&mut held.state.faces, id);
            let face = held.state.faces.held(id);
            places.push(face.at());
            depart_in(&mut held.state, face);
            assert_eq!(
                held.state.faces.held(id).at(),
                usize::MAX,
                "face {id}'s place holds no face a lookup finds"
            );
        }
        assert_eq!(places, [1, 2]);
        assert_eq!(
            tokens_used(held.state.faces.maker()),
            4,
            "their rows kept in the session's pool, with the faces' sets"
        );
        assert!(
            add_in(&mut held.state, 7, &SessionLimits::defaults()).is_none(),
            "no face takes a place kept for the tokens of the face that went"
        );
        assert!(
            held.state.faces.next_standing(1).is_none(),
            "a walk of the faces passes over the places of those that went"
        );
        assert!(
            !let_go_if_spent_in(&mut held.state, 1),
            "a place is not let go of while its tokens are owed"
        );
        assert!(
            held.state.faces.retracting(),
            "CONTROL: the faces that went still owe their tokens"
        );
        assert!(heard.lock().unwrap().is_empty(), "CONTROL: nothing handed");
        // The read hands each token it takes to the subscribers itself; here the test is that
        // read, and the subscriber's sink is told nothing.
        {
            let mut news = wz_session_core::declare::liveliness_subscriber::TokenNews::default();
            while held
                .state
                .departed
                .take_lost_token(&held.state.matching, &mut held.state.faces, &mut news)
                .is_some()
            {
                assert!(news.said_alone(), "no other token is on its key");
                let sample = news.sample();
                assert!(
                    sample.kind == LivelinessSampleKind::Delete,
                    "a lost token is retracted"
                );
                heard
                    .lock()
                    .unwrap()
                    .push((sample.keyexpr.to_owned(), sample.token_id));
            }
            assert!(!held.state.faces.retracting(), "every token retracted");
        }
        assert_eq!(
            *heard.lock().unwrap(),
            [
                ("demo/5/1".to_owned(), 1),
                ("demo/5/3".to_owned(), 3),
                ("demo/6/2".to_owned(), 2),
                ("demo/6/4".to_owned(), 4),
            ],
            "in the order of the places, each face's in ascending id"
        );
        assert_eq!(
            tokens_used(held.state.faces.maker()),
            0,
            "and their rows went back"
        );
        for at in places {
            assert!(
                let_go_if_spent_in(&mut held.state, at),
                "the place at {at} is owed nothing and goes"
            );
        }
        let next =
            add_in(&mut held.state, 7, &SessionLimits::defaults()).expect("the place a face left");
        assert_eq!(next.at(), 1, "the first place a face left");
        let standing = |from| held.state.faces.next_standing(from).map(|(place, _)| place);
        assert_eq!(standing(0), Some(0), "the dial role's face stood");
        assert_eq!(standing(1), Some(1), "the face that took the place left");
        assert_eq!(standing(2), None, "past the last face held");
        assert_eq!(
            row_in(&mut held.state.faces, 7).peer.tokens().count(),
            0,
            "the face that comes holds none of the tokens retracted"
        );
    }

    /// The faces other than the one a call acts on, which its matching verdicts count, are the
    /// other faces the table holds: the dial role's where the call is another face's, and none that
    /// went. Turned red by others that count the caller's set, leave out the dial role's, or read a
    /// place no face holds.
    #[cfg(wz_counts_others)]
    #[test]
    fn the_other_faces_of_a_call_are_the_other_faces_held() {
        let mut held = held(3);
        put_in(&mut held.state, 0, DIAL_FACE, &SessionLimits::defaults());
        let five = add_in(&mut held.state, 5, &SessionLimits::defaults()).expect("a free place");
        let six = add_in(&mut held.state, 6, &SessionLimits::defaults()).expect("a free place");
        for (id, key) in [(DIAL_FACE, "demo/dial"), (5, "demo/5"), (6, "demo/6")] {
            declare_on(
                &mut held.state.app,
                row_in(&mut held.state.faces, id),
                1,
                key,
            );
        }
        let others_of_face = |held: &mut Held, face| {
            let mut seen = None;
            let mut hand = Dispatch::over(&mut held.state);
            hand.control().with_face(face, false, |_, _, _, _, others| {
                let has = |key: &str| {
                    others.0.call(HoldsFace::new(&mut |set| {
                        set.peer.remote_subscribers().has_matching(key)
                    }))
                };
                seen = Some([has("demo/dial"), has("demo/5"), has("demo/6")]);
            });
            seen
        };
        assert_eq!(others_of_face(&mut held, five), Some([true, false, true]));
        let dial = held.state.faces.held(DIAL_FACE);
        assert_eq!(others_of_face(&mut held, dial), Some([false, true, true]));
        remove_in(&mut held.state, six);
        assert_eq!(
            others_of_face(&mut held, five),
            Some([true, false, false]),
            "a face that went is counted no more"
        );
        assert_eq!(
            others_of_face(&mut held, six),
            None,
            "the key of a face that went finds nothing"
        );
    }

    /// A dispatch tells the declaration watches it is handed, the ones the session's state holds
    /// beside the registry: a link's frame reads its peer once a watch is held there, and not
    /// before. Turned red by a dispatch that reaches watches of its own rather than the ones
    /// handed to it, which hold no watch.
    #[cfg(feature = "remote-declaration-watch")]
    #[test]
    fn a_dispatch_tells_the_watches_held_beside_the_registry() {
        const FACE: HeldFace = HeldFace::new(0, DIAL_FACE);
        let mut held = held(1);
        put_in(&mut held.state, 0, DIAL_FACE, &SessionLimits::defaults());
        Dispatch::over(&mut held.state).hear_decl_link(FACE, || {
            panic!("CONTROL: no watch is held, so no peer is read")
        });
        let sink = wz_capi_port::DeclWatchSink::shared(
            |_: wz_session_core::decl_watch::DeclWatchEvent<'_>| {},
        );
        held.state
            .decl_watches
            .add(
                &mut *held.state.app,
                wz_session_core::decl_watch::DeclPlane::Subscribers,
                wz_session_core::decl_watch::DeclWatchKey::default(),
                &held.state.keys,
                sink,
            )
            .map_err(|(refused, _)| refused)
            .expect("the session's watches have room for one");
        let read = core::cell::Cell::new(false);
        Dispatch::over(&mut held.state).hear_decl_link(FACE, || {
            read.set(true);
            None
        });
        assert!(
            read.get(),
            "the watch held beside the registry hears the link"
        );
    }

    /// A dispatch hands its planes the delivery it borrows, the one the session's state holds, and
    /// no copy of it: what a plane reaches through it is the state's own. Turned
    /// red by a dispatch that hands `with` a delivery of its own.
    #[test]
    fn a_dispatch_hands_its_planes_the_states_own_delivery() {
        let mut held = held(1);
        put_in(&mut held.state, 0, DIAL_FACE, &SessionLimits::defaults());
        let dial = held.state.faces.held(DIAL_FACE);
        let own = core::ptr::addr_of!(held.state.delivery);
        let mut handed = None;
        let mut hand = Dispatch::over(&mut held.state);
        assert!(
            hand.control()
                .with_face(dial, false, |_, delivery, _, _, _| {
                    handed = Some(core::ptr::eq(&*delivery, own));
                }),
            "CONTROL: the dial role's face is held"
        );
        assert_eq!(handed, Some(true), "the state's own delivery");
    }

    /// The parts the control arms read are the state's own: a lookup through them hands the state's
    /// own delivery and is counted there, and a lookup that writes the face's tables marks the
    /// matching listeners' read as stale. The CONTROL is the dial role's face, which the parts find.
    /// Turned red by parts that borrow a copy of the delivery or of where the matching listeners
    /// were read, which leaves the state's own unmoved.
    #[cfg(feature = "std")]
    #[test]
    fn the_control_parts_are_the_states_own() {
        let mut held = held(1);
        put_in(&mut held.state, 0, DIAL_FACE, &SessionLimits::defaults());
        let dial = held.state.faces.held(DIAL_FACE);
        let own = core::ptr::addr_of!(held.state.delivery);
        let looked = held.state.delivery.counts.face_lookups;
        let written = held.state.matching.written();
        let mut handed = None;
        assert!(
            Dispatch::over(&mut held.state).control().with_face(
                dial,
                true,
                |_, delivery, _, _, _| {
                    handed = Some(core::ptr::eq(&*delivery, own));
                }
            ),
            "CONTROL: the dial role's face is held"
        );
        assert_eq!(handed, Some(true), "the state's own delivery");
        assert_eq!(
            held.state.delivery.counts.face_lookups,
            looked + 1,
            "one lookup, counted in the state's delivery"
        );
        assert_eq!(
            held.state.matching.written(),
            written + 1,
            "the write is marked where the state reads its matching listeners"
        );
    }

    /// A lost link read through the control parts leaves its face's set owing the liveliness
    /// subscribers its peer's tokens and marks the matching listeners' read as stale; a face the
    /// table does not hold owes nothing. The CONTROL is the set before the loss, which owes none.
    /// Turned red by `ControlParts::lose_face` telling another face's set it owes, or flushing a
    /// face's declarations without the write the matching listeners read.
    #[cfg(all(feature = "std", feature = "liveliness", feature = "listen"))]
    #[test]
    fn a_lost_link_read_through_the_control_parts_owes_its_faces_tokens_alone() {
        use wz_session_core_test_support as fx;

        let mut held = held(2);
        put_in(&mut held.state, 0, DIAL_FACE, &SessionLimits::defaults());
        let delivery = &mut held.state.delivery;
        let peer = &mut row_in(&mut held.state.faces, DIAL_FACE).peer;
        let declare = fx::stamped(fx::declare(fx::decl_token(4, 0, Some("demo/a"))));
        let (_, mut subscribers) = held.state.app.tables.liveliness_mut();
        let wz_session_core::peer_tables::PeerTablesMut {
            subscribers: aliases,
            remote,
            ..
        } = peer.views_mut();
        remote.into_tokens().dispatch_declare_historical(
            &mut subscribers,
            delivery,
            &declare.body,
            aliases.into_shared().mapping_spaces(),
            false,
        );
        assert!(
            !held.state.faces.retracting(),
            "CONTROL: no set owes a retraction before the loss"
        );
        Dispatch::over(&mut held.state).control().lose_face(9);
        assert!(
            !held.state.faces.retracting(),
            "a face the table does not hold owes nothing"
        );
        let written = held.state.matching.written();
        Dispatch::over(&mut held.state)
            .control()
            .lose_face(DIAL_FACE);
        assert!(
            held.state.faces.retracting(),
            "the lost link's face owes its peer's token"
        );
        assert!(
            held.state.matching.written() > written,
            "the flush is a write the matching listeners read"
        );
    }

    /// A dispatch counts its lookups of a face's set in the delivery of the state it borrows, and a
    /// read of what the peers declared counts its searches there too: the tests' counts are the
    /// state's own, made where the work is. The CONTROL is the dial role's face, which the
    /// dispatch finds. Turned red by a count kept anywhere the state's delivery does not hold,
    /// which leaves these unmoved.
    #[cfg(feature = "std")]
    #[test]
    fn the_dispatch_counts_lie_in_the_delivery_the_dispatch_borrows() {
        let mut held = held(1);
        put_in(&mut held.state, 0, DIAL_FACE, &SessionLimits::defaults());
        let dial = held.state.faces.held(DIAL_FACE);
        let looked = held.state.delivery.counts.face_lookups;
        assert!(
            Dispatch::over(&mut held.state)
                .control()
                .with_face(dial, false, |_, _, _, _, _| {}),
            "CONTROL: the dial role's face is held"
        );
        assert_eq!(
            held.state.delivery.counts.face_lookups,
            looked + 1,
            "one lookup, counted in the state's delivery"
        );
        let searched = held.state.delivery.counts.peer_looks();
        assert!(
            !Peers::of(&held.state).declares(Plane::Subscribers, "demo/none"),
            "no peer declares it"
        );
        assert_eq!(
            held.state.delivery.counts.peer_looks(),
            searched + 1,
            "one search, counted in the state's delivery"
        );
    }

    /// What a write filter addressed to one node reads asks whose peer each face is by the face's
    /// place, which the walk is at, and reads the declarations of that node's face alone. Turned
    /// red by an ask by the face's id, which has to be searched for in the table again at each face
    /// ([`FaceNodes::names`]).
    #[cfg(all(
        feature = "std",
        feature = "publish-target",
        any(feature = "listen", feature = "group")
    ))]
    #[test]
    fn a_filter_addressed_to_one_node_asks_each_face_by_its_place() {
        /// A node named by the place of its face.
        fn at_place(_: &FaceTable<LinklessParts>, at: usize, node: &[u8]) -> bool {
            node.first().copied().map(usize::from) == Some(at)
        }
        let mut held = held(2);
        put_in(&mut held.state, 0, DIAL_FACE, &SessionLimits::defaults());
        let face = add_in(&mut held.state, 5, &SessionLimits::defaults()).expect("a free place");
        assert_eq!((face.at(), face.id()), (1, 5), "CONTROL");
        let mut peers = Peers::of(&held.state);
        peers.names = Some(at_place);
        let faces_read = |node: u8| {
            let before = FACES_ASKED.get();
            assert!(!peers.declares_at(Plane::Subscribers, "demo/none", &[node]));
            FACES_ASKED.get() - before
        };
        assert_eq!(faces_read(1), 1, "the face at the place");
        assert_eq!(faces_read(5), 0, "no face is at the place its id numbers");
    }

    /// A face's row lies in the session's table of faces at the face's place, of the kind its
    /// maker names, found by its place and id and by no other id; the place it leaves holds
    /// nothing after. The CONTROL is the dial role's face, which stays. Turned red by a row kept
    /// anywhere but its place of the table, a place taken with no kind, or a row found under an
    /// id that is not its face's.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn a_faces_row_lies_in_the_tables_place_of_its_face() {
        use wz_session_core::face_table::FaceKind;
        let mut held = held(2);
        let dial = put_in(&mut held.state, 0, DIAL_FACE, &SessionLimits::defaults());
        let five = add_in(&mut held.state, 5, &SessionLimits::defaults()).expect("a free place");
        assert_eq!(held.state.faces.kind(0), Some(FaceKind::Dial));
        assert_eq!(held.state.faces.kind(five.at()), Some(FaceKind::Taken));
        let place: *const FaceRow = &*held
            .state
            .faces
            .get(five.at())
            .expect("the place is held")
            .row;
        let found: *const FaceRow = held.state.faces.set_mut(five).expect("its row");
        assert_eq!(found, place, "the row found is the one its place holds");
        assert!(
            held.state
                .faces
                .set_mut(HeldFace::new(five.at(), 6))
                .is_none(),
            "another id finds nothing at the place"
        );
        remove_in(&mut held.state, five);
        assert!(
            held.state.faces.kind(five.at()).is_none(),
            "the place is free"
        );
        assert!(held.state.faces.set_mut(five).is_none());
        assert!(held.state.faces.set_mut(dial).is_some(), "CONTROL");
    }

    /// What a face's watchers are still to be told of it is a column of its place in the table: a
    /// departure held there is the place's, read through the table, and a place marked departed
    /// holds no face any lookup or walk finds, while the place stays held. The CONTROL is the same
    /// place before anything is held untold in it. Turned red by an untold change kept anywhere
    /// but the place's told column, or a departed place still found as its face (`Standing::next`).
    #[cfg(all(feature = "connectivity", any(feature = "listen", feature = "group")))]
    #[test]
    fn a_departure_untold_is_held_in_the_places_told_column() {
        use wz_session_core::face::{FaceLinkRow, FaceSnapshot, LinkSnapshot};
        use wz_session_core::face_plane::FaceReports;
        let face = FaceSnapshot {
            zid: [5; 16],
            whatami: 1,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            links: wz_session_core::face::FaceLinks::one(LinkSnapshot::unicast(
                "tcp/a:1", "tcp/b:2", None, 512,
            )),
            closed_whole: false,
        };
        let (row, _) = FaceLinkRow::of_snapshot(&face, 0).expect("the face's one link");
        let mut held = held(2);
        put_in(&mut held.state, 0, DIAL_FACE, &SessionLimits::defaults());
        let five = add_in(&mut held.state, 5, &SessionLimits::defaults()).expect("a free place");
        let told = |held: &Held| {
            let place = held
                .state
                .faces
                .get(five.at())
                .expect("the place stays held");
            (place.told.owes_departure(), place.told.departed)
        };
        assert_eq!(told(&held), (false, false), "CONTROL: nothing untold");
        {
            let SessionState {
                faces, watchers, ..
            } = &mut held.state;
            let place = faces.get_mut(five.at()).expect("held");
            let seat = super::super::told::RowAt::Face(five.at()).seat();
            watchers.went(&mut place.told.untold, row, seat);
            place.told.departed = true;
        }
        assert_eq!(told(&held), (true, true), "the departure is the place's");
        assert!(
            held.state.faces.set_mut(five).is_none(),
            "a departed place holds no face"
        );
        // Every walk of the rows steps through the one standing walk, built in every form.
        assert_eq!(
            super::standing(&held.state.faces).count(),
            1,
            "the dial role's face alone"
        );
        assert_eq!(
            held.state.faces.held(5).at(),
            usize::MAX,
            "a departed face is found by no id"
        );
        assert_eq!(
            held.state.faces.held(DIAL_FACE).at(),
            0,
            "CONTROL: the dial role's is"
        );
    }

    /// A retraction a face is told in two messages, the end of an aggregated answer and its own, is
    /// told again from the one its link had no room for, so each end leaves once: zenoh-pico's client
    /// closes its session at the end of an id it does not hold
    /// (`vendor/zenoh-pico/src/session/interest.c` @ `if (prev_decl == NULL) {`). Turned red by the
    /// second message told past the first (`replay::tell_asked`).
    #[cfg(all(feature = "interest-answer", feature = "listen", not(wz_told_at_once)))]
    #[test]
    fn a_retraction_told_in_two_messages_leaves_each_end_once() {
        use super::super::replay::{tell_asked, Delta};
        use sce_forge_runtime::codec::SceCursor;
        use wz_session_core::pubsub::{KeptTold, OnLinkInterest};
        const GONE: u32 = 900;
        let mut held = held(2);
        put_in(&mut held.state, 0, DIAL_FACE, &SessionLimits::defaults());
        let five = add_in(&mut held.state, 5, &SessionLimits::defaults()).expect("a free place");
        let SessionState { faces, app, .. } = &mut held.state;
        let app: &mut App<_> = app;
        let tables = &mut app.tables;
        let peer = &mut faces.set_mut(five).expect("the face is held").peer;
        let asked = wz_session_core::interest_build::build_interest_kinds_with_aggregate(
            7,
            wz_session_core::interest_build::InterestKinds::SUBSCRIBERS,
            true,
            true,
            true,
            0,
            Some("live/a"),
        )
        .expect("a literal key builds")
        .try_as_borrowed()
        .expect("a borrowed view")
        .encode_to_vec();
        let asked = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&asked))
            .expect("it decodes");
        peer.subscribers_mut().tell_every_unasked();
        let mut answer = None;
        peer.subscribers_mut().take_link_interest(
            tables,
            &asked,
            0,
            true,
            OnLinkInterest::new(&mut |_, read| {
                answer = Some(read.by.id());
                KeptTold {
                    subscribers: true,
                    queryables: None,
                    whole: true,
                    keeps_key: false,
                }
            }),
            (&mut wz_session_core::wireexpr_resolve::KeyexprBuf::new()).into(),
        );
        let gone = Delta::EntityGone {
            kind: wz_session_core::session_actions::DeclaredKind::Subscriber,
            id: GONE,
            names: None,
            #[cfg(feature = "group")]
            groups: None,
            key: Some("live/*"),
            #[cfg(feature = "key-wire-forms")]
            whole: None,
        };
        let mut ends = alloc::vec::Vec::new();
        for first in [None, Some(true)] {
            let mut answers = [first].into_iter();
            let took = tell_asked(
                &mut |told: &Delta<'_>, _| {
                    let took = answers.next().unwrap_or(Some(true));
                    if let (Some(true), Delta::EntityGone { id, .. }) = (took, told) {
                        ends.push(*id);
                    }
                    took
                },
                &gone,
                peer.subscribers_mut(),
                tables,
            );
            assert_eq!(took, first);
        }
        assert_eq!(ends, [answer.expect("the Interest is kept"), GONE]);
    }

    /// A group's face holds its members' aliases together, what the open reserved for it, and the
    /// face that takes its place after it holds one peer's again, its set built anew.
    #[cfg(feature = "multicast-declarations")]
    #[test]
    fn a_groups_face_holds_its_members_aliases_and_the_next_face_one_peers() {
        use wz_session_core::limit_binding::Quota;
        use wz_session_core::limits::MaxPeerKeyexprAliasesHeld;
        let group = Quota::at_most(crate::arena::GROUP_FACE_ALIASES);
        if MaxPeerKeyexprAliasesHeld::select(group).is_err() {
            // A build whose limits keep the build's value alone states no quota of a face.
            return;
        }
        let fewer = MaxPeerKeyexprAliasesHeld::select(Quota::at_most(2))
            .expect("two is inside the domain where a group's quota is");
        let mut held = held(2);
        let mut faces =
            TestFaces::with_dial(held.state.faces.maker_mut(), &SessionLimits::defaults());
        let face = faces
            .add(held.state.faces.maker_mut(), 5)
            .expect("a free place");
        let quota = |set: &FaceRow| set.peer.subscribers().alias_quota().get();
        let one_peer = quota(&*faces.of(5));
        faces.of(5).peer.subscribers_mut().limit_aliases_to(fewer);
        assert_eq!(quota(&*faces.of(5)), Quota::at_most(2), "CONTROL");
        faces
            .of(5)
            .hold_aliases_for(crate::arena::GROUP_FACE_ALIASES);
        assert_eq!(
            quota(&*faces.of(5)),
            group,
            "the group's face holds every member's"
        );
        faces.remove(&mut held.state.departed, face);
        faces
            .add(held.state.faces.maker_mut(), 6)
            .expect("the place the group left");
        assert_eq!(
            quota(&*faces.of(6)),
            one_peer,
            "the next face's set holds one peer's"
        );
        drop(faces);
    }
}
