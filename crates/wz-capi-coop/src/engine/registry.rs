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
//!   Responses. The session's gets asked of the face are legs of the session's one relation of
//!   them ([`Legs`]), keyed by the face, not a table of the face's. A face's row is a column of its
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
//! What builds each face's set ([`Sets`]), what the faces that went owe ([`Departed`]), the legs of
//! the session's gets ([`Legs`]), its delivery and its declaration watches are parts of the
//! session's state, each written at its place by the open (`PartsAt`), and this module keeps no
//! value of its own beside them. A dispatch of a face is handed the session's state and the face
//! table together, each borrowed for it ([`Dispatch`]).
//!
//! A matching listener on a publisher matches while ANY face's peer holds a subscriber for it,
//! so the verdicts that one face's dispatch reaches count the other faces' declarations beside
//! its own (`OtherSets`, `slot_observer::OtherPeers`).

#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use super::decl_watch::WatchObserver;
#[cfg(feature = "queryable")]
use wz_session_core::bounded::Static;
#[cfg(wz_lent)]
use wz_session_core::bounded::{Arena, LendRefused, RowCount, TableLender};
use wz_session_core::driver_loop::InPlaceRecord;

use crate::RowPolicy;
use wz_session_core::driver_loop::IterationEvent;
#[cfg(wz_lent)]
use wz_session_core::key_arena::{lend_region, KeySpace};
#[cfg(wz_lent)]
use wz_session_core::limits::SessionLimits;
#[cfg(wz_lent)]
use wz_session_core::peer_tables::lend_peer_pools;
#[cfg(not(wz_round))]
use wz_session_core::pubsub::LentPush;
#[cfg(feature = "queryable")]
use wz_session_core::reply_stage::FinalStage;
use wz_session_core::response_sink::{DeclareReplySink, LivelinessGetPrune, ResponseSink};
#[cfg(not(any(feature = "listen", feature = "group")))]
use wz_session_core::slot_observer::NoOtherPeers;
use wz_session_core::slot_observer::NoRequesters;
#[cfg(not(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
)))]
use wz_session_core::slot_observer::NoSink;
#[cfg(any(feature = "listen", feature = "group"))]
use wz_session_core::slot_observer::OtherPeers;
use wz_session_core::slot_observer::{ObserverSinks, SlotObserverOf, TakenAhead};

#[cfg(wz_lent)]
use super::CoopTables;
#[cfg(feature = "query")]
use super::GetCall;
use super::{RoundDelivery, SubscriberRow};
#[cfg(wz_lent)]
use crate::arena::{FacePeers, GetTables};
#[cfg(all(feature = "query", any(feature = "liveliness-get", wz_on_use)))]
use wz_session_core::get_legs::GetLegs;
#[cfg(feature = "query")]
use wz_session_core::get_legs::{LegChain, LegFaces, LegHeads, Legs as CoreLegs};
use wz_session_core::session_state::{MatchingRead, SessionState};
#[cfg(feature = "query")]
use wz_session_core::session_tables::{GetKind, PendingGetHandle};

use wz_session_core::declare::matching::MatchingSink;
use wz_session_core::link_life::{LinkRole, LinkTimes};
use wz_session_core::session_tables::{PeerDeclarations, Plane};

#[allow(unused_imports)]
use crate::prelude::*;
use core::mem::ManuallyDrop;
use core::mem::MaybeUninit;
#[cfg(wz_lent)]
use core::ptr;
#[cfg(any(wz_lent, wz_round))]
use core::ptr::NonNull;

/// A face of the session, named for as long as the session holds it.
pub(super) type FaceId = u64;

/// The dial role's face, as `wz-capi-core`'s registry names it: accepted faces take the ids
/// beneath it.
pub(super) const DIAL_FACE: FaceId = 1 << 62;

/// The places of the face table a get may hold a leg on at once: every place the face table has.
#[cfg(all(feature = "query", not(any(wz_lent, wz_on_use))))]
const LEG_PLACES: usize = FACE_SETS;
#[cfg(all(feature = "query", any(wz_lent, wz_on_use)))]
const LEG_PLACES: usize = crate::arena::MAX_FACE_SETS;

/// The holders of a get's legs: each place of the face table and, where the session answers its
/// own gets, its own queryables (`LOCAL_FACE`).
#[cfg(feature = "query")]
const LEG_FACES: usize = LEG_PLACES + cfg!(feature = "local-queryable") as usize;

/// The most legs of the session's queries held at once: a query has at most one leg on each
/// holder, so no more than the session holds pending on every holder.
#[cfg(feature = "query")]
const QUERY_LEGS: usize = wz_session_core::caps::MAX_PENDING_QUERIES.saturating_mul(LEG_FACES);

/// The most legs of the session's liveliness snapshots held at once, as [`QUERY_LEGS`] counts a
/// query's.
#[cfg(feature = "liveliness-get")]
const SNAPSHOT_LEGS: usize =
    wz_session_core::caps::MAX_PENDING_LIVELINESS_GETS.saturating_mul(LEG_FACES);

/// The legs of the session's gets, one relation for the session, each leg keyed by the face it was
/// asked of and chained by it from the face's row (`FaceLegs`): the session core's legs part
/// ([`CoreLegs`]) at this engine's keys, policy and bounds, its snapshots' relation where the
/// session asks snapshots and the chain of its own queryables' legs under `LOCAL_FACE` where it
/// has them. What a get is (its gate, consolidation, deadline, callback and the Finals it is owed)
/// is its row's; the engine hands every reply and Final of a face to these legs itself, in both
/// forms, so the observer's fan carries none. The session's state holds them as its gets' part
/// (`SessionParts::Gets`).
#[cfg(feature = "query")]
pub(super) type Legs =
    CoreLegs<FaceId, PendingGetHandle, RowPolicy, QUERY_LEGS, SnapshotLegs, OwnLegsOf>;

/// The legs of the session's liveliness snapshots, under their Interest ids: none where the
/// session asks no snapshot.
#[cfg(feature = "liveliness-get")]
pub(super) type SnapshotLegs = GetLegs<FaceId, PendingGetHandle, RowPolicy, SNAPSHOT_LEGS>;
#[cfg(all(feature = "query", not(feature = "liveliness-get")))]
pub(super) type SnapshotLegs = wz_session_core::get_legs::NoLegs;

/// The legs on the session's own queryables, which no face's row holds, and how their replies are
/// read: none where the session has no queryable of its own.
#[cfg(feature = "local-queryable")]
pub(super) type OwnLegsOf = wz_session_core::get_legs::OwnQueryables;
#[cfg(all(feature = "query", not(feature = "local-queryable")))]
pub(super) type OwnLegsOf = wz_session_core::get_legs::NoLegs;

/// The heads of the chains of face `face`'s legs, in its row in the face table: `None` for a face
/// the table does not hold.
#[cfg(feature = "query")]
fn face_legs(faces: &mut dyn FaceSets, face: FaceId) -> Option<&mut FaceLegs> {
    let held = faces.held(face);
    faces.set_mut(held).map(|row| &mut row.legs)
}

#[cfg(feature = "query")]
impl LegHeads for FaceLegs {
    fn queries(&mut self) -> &mut LegChain {
        &mut self.queries
    }

    fn snapshots(&mut self) -> Option<&mut LegChain> {
        #[cfg(feature = "liveliness-get")]
        {
            Some(&mut self.snapshots)
        }
        #[cfg(not(feature = "liveliness-get"))]
        {
            None
        }
    }
}

/// The face table as the session core's legs reach it: each face's heads in its row, and the
/// session's own queryables under `LOCAL_FACE`, which no row is.
#[cfg(feature = "query")]
impl LegFaces<FaceId> for dyn FaceSets + '_ {
    type Heads = FaceLegs;

    fn heads_of(&mut self, face: FaceId) -> Option<&mut FaceLegs> {
        face_legs(self, face)
    }

    fn holds(&self, face: FaceId) -> bool {
        self.set(self.held(face)).is_some()
    }

    fn is_own(face: FaceId) -> bool {
        #[cfg(feature = "local-queryable")]
        {
            face == LOCAL_FACE
        }
        #[cfg(not(feature = "local-queryable"))]
        {
            let _ = face;
            false
        }
    }
}

/// The legs of a session whose tables take their memory on use: no leg held, the queries' legs
/// at most `rows.queries` and, with `liveliness-get`, the snapshots' at most
/// `rows.liveliness_gets`, each taking its memory at its first leg. A leg keeps no key and states
/// no quota (its get's row does).
#[cfg(all(feature = "query", wz_on_use))]
pub(super) fn counted_legs(rows: wz_session_core::slot_observer::RequesterRows) -> Legs {
    #[cfg(feature = "liveliness-get")]
    let snapshots = GetLegs::counted(rows.liveliness_gets);
    #[cfg(not(feature = "liveliness-get"))]
    let snapshots = wz_session_core::get_legs::NoLegs;
    Legs::of(
        GetLegs::counted(rows.queries),
        snapshots,
        OwnLegsOf::default(),
    )
}

/// What builds each face's set where its record lies as the face is made, and how many places the
/// session's faces take: from the span the open reserved for the face's place, its peer's rows in
/// the session's pools, where the open lends the tables, or counted where they take their memory on
/// use; a build whose region lays its one face's set out builds none. The session's table of faces
/// holds it as its maker ([`FaceTable`]'s `maker`), which each taker of a place is handed to make
/// the face's row there.
pub(super) struct Sets {
    #[cfg(any(wz_lent, wz_on_use))]
    source: sets::SetSource,
}

impl Sets {
    /// The sets' part that builds each face's set from `source`.
    #[cfg(any(wz_lent, wz_on_use))]
    pub(super) fn of(source: sets::SetSource) -> Self {
        Self { source }
    }

    /// The sets' part of a session of the build's shape: its one face's set lies in its region.
    #[cfg(not(any(wz_lent, wz_on_use)))]
    pub(super) const fn none() -> Self {
        Self {}
    }

    /// Build in `place`, which is overwritten without dropping what it held, the set columns of
    /// the row of the face that takes place `at` of the face table: its tables held to the
    /// session's limits, their keys in the session's keys, their rows lent from the place's span or
    /// counted, a set of no rows for the dial role's face of a session that dials nothing
    /// (`sets::SetSource::build`). The face's record holds the row where it lies from then on, and
    /// writes the face's number and life into it ([`FaceRow::write_face`]).
    #[cfg(any(wz_lent, wz_on_use))]
    pub(super) fn make_set(&mut self, at: usize, place: &mut MaybeUninit<RowHold>) {
        self.source.build(at, place);
    }

    /// How many places the session's faces take: the places of every table of the session's faces,
    /// as the table made by these sets has them (`FaceTable::places`).
    #[cfg(test)]
    pub(super) fn face_places(&self) -> usize {
        #[cfg(any(wz_lent, wz_on_use))]
        {
            self.source.places()
        }
        #[cfg(not(any(wz_lent, wz_on_use)))]
        {
            FACE_SETS
        }
    }
}

/// What the faces that went still owe the program, kept apart from the faces' records: the tokens
/// a lost link's peer declared that the liveliness subscribers were not told were retracted
/// before its face went, in the order the faces went (`owed::Owed`), and the count of the changes
/// of what the lost links' tokens owe that move no other count. The session's state holds it as
/// its departed part (`SessionParts::Departed`). A session of no face besides the dial role's (a
/// build without `listen` and `group`) removes none, and holds nothing here.
pub(super) struct Departed {
    /// The tokens of the faces that went before each was retracted, reached through the methods
    /// below and by the registry, whose module the table's type is private to.
    #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
    owed: owed::Owed,
    /// The changes of what the lost links' tokens still owe the liveliness subscribers
    /// (`Self::retracting`) that move no other count: a link's loss and each retraction taken.
    /// What the session's due is read off (`Core::due_inputs`).
    #[cfg(all(
        feature = "liveliness",
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    retractions_moved: u32,
}

impl Departed {
    /// What a session whose open lends its tables owes before any face went: the tokens' table of
    /// no row, which the open's walk lends its rows (`Self::places`).
    #[cfg(wz_lent)]
    pub(super) fn rowless() -> Self {
        Self {
            #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
            owed: owed::Owed::rowless(),
            #[cfg(all(
                feature = "liveliness",
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            retractions_moved: 0,
        }
    }

    /// What a session whose tables take their memory on use owes before any face went: the tokens'
    /// relation counted for what the faces of `peers` that may go hold, held to `limits`.
    #[cfg(wz_on_use)]
    pub(super) fn counted(
        peers: &crate::arena::FacePeers,
        limits: &wz_session_core::limits::SessionLimits,
    ) -> Self {
        #[cfg(not(all(feature = "liveliness", any(feature = "listen", feature = "group"))))]
        let _ = (peers, limits);
        Self {
            #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
            owed: owed::Owed::counted(peers, limits),
            #[cfg(all(
                feature = "liveliness",
                not(wz_round),
                feature = "threads",
                any(feature = "listen", feature = "group")
            ))]
            retractions_moved: 0,
        }
    }

    /// What a session of the build's shape owes: nothing, as its one face never goes.
    #[cfg(not(any(wz_lent, wz_on_use)))]
    pub(super) const fn none() -> Self {
        Self {}
    }

    /// The count of the changes of what the lost links' tokens owe that move no other count.
    #[cfg(all(
        feature = "liveliness",
        not(wz_round),
        feature = "threads",
        any(feature = "listen", feature = "group")
    ))]
    pub(super) fn retractions_moved(&self) -> u32 {
        self.retractions_moved
    }

    /// A lost link's tokens owe one retraction fewer or more: what the session's due reads.
    #[cfg(feature = "liveliness")]
    fn retractions_changed(&mut self) {
        #[cfg(all(
            feature = "liveliness",
            not(wz_round),
            feature = "threads",
            any(feature = "listen", feature = "group")
        ))]
        {
            self.retractions_moved = self.retractions_moved.wrapping_add(1);
        }
    }

    /// The link of face `id` was lost: every token its peer declared is gone, and the liveliness
    /// subscribers are to be told each is. The face's set owes them the retractions until
    /// `Dispatch::retract_owed` or `Departed::take_lost_token` has handed every one, or the face
    /// goes and they are owed apart.
    #[cfg(feature = "liveliness")]
    pub(super) fn lose_tokens(&mut self, faces: &mut dyn FaceSets, id: FaceId) {
        self.retractions_changed();
        let held = faces.held(id);
        if let Some(face) = faces.set_mut(held) {
            face.retracting = true;
        }
    }

    /// Whether a face whose link was lost still owes the liveliness subscribers a token's
    /// retraction (`Departed::take_lost_token`): one `faces` holds, or one that went before its
    /// tokens were all handed, whose tokens wait apart (`Self::owe_tokens_of`).
    #[cfg(all(feature = "liveliness", not(wz_round)))]
    pub(super) fn retracting(&self, faces: &dyn FaceSets) -> bool {
        #[cfg(any(feature = "listen", feature = "group"))]
        if !self.owed.is_empty() {
            return true;
        }
        let mut retracting = false;
        faces.each(&mut |_, set| retracting = retracting || set.retracting);
        retracting
    }

    /// Keep apart what `set`, the set of face `face`, still owes the liveliness subscribers as the
    /// face goes: the tokens of a lost link not retracted yet, which [`Dispatch::retract_owed`]
    /// hands after those owed before them, its token table left empty.
    #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
    fn owe_tokens_of(&mut self, set: &mut FaceRow, face: FaceId) {
        if !core::mem::take(&mut set.retracting) {
            return;
        }
        self.owed.owe(face, &mut set.peer.tokens);
    }

    /// The next token a face whose link was lost owes the liveliness subscribers, its row
    /// unbound and its `Delete` written into `news`, for a read that hands it to them one row at
    /// a time with the session let go of: whether there was one. They go in the order
    /// `Dispatch::retract_owed` hands them where the round does: those of the faces `faces` holds
    /// first, then those of the faces that went, in the order they went, each face's in ascending
    /// id. A face left owing none retracts no more, and the tokens a face that went owed are let
    /// go of, their rows back in the session's pool, once the last is taken.
    #[cfg(all(feature = "liveliness", not(wz_round)))]
    pub(super) fn take_lost_token(
        &mut self,
        matching: &MatchingRead,
        faces: &mut dyn FaceSets,
        news: &mut wz_session_core::declare::liveliness_subscriber::TokenNews,
    ) -> bool {
        self.retractions_changed();
        let mut taken = false;
        faces.each_mut(&mut |_, set| {
            if !set.retracting {
                return true;
            }
            taken = set.peer.tokens.take_lost(&mut *news);
            if taken {
                return false;
            }
            set.retracting = false;
            true
        });
        #[cfg(any(feature = "listen", feature = "group"))]
        if !taken {
            taken = self.owed.take_lost(news);
        }
        if taken {
            matching.wrote();
        }
        taken
    }

    /// Whether a face may be added beside those `faces` holds: the tokens every face that may go
    /// holds, the new one's among them, fit what the faces that went may owe
    /// (`owed::Owed::admits_face`). A refusal is answered as a face past the session's faces is.
    #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
    pub(super) fn admits_face(&mut self, faces: &dyn FaceSets) -> bool {
        let mut may_go = 0_usize;
        faces.each(&mut |id, _| {
            if id != DIAL_FACE {
                may_go = may_go.saturating_add(1);
            }
        });
        self.owed.admits_face(may_go)
    }
}

/// Admit `reply` to the get `get` names under its standing, gate and consolidation
/// (`SessionTables::admit_reply`): the call begun on its row for a reply let through, to make once
/// the session is let go of; none for one held back or dropped.
/// Out of line: a peer's Response, the session's own reply and a snapshot's token are admitted by
/// this one body, the kind passed as data, not folded into a copy for each.
#[cfg(feature = "query")]
#[inline(never)]
fn admit_to(
    tables: &mut super::CoopTables,
    get: PendingGetHandle,
    answers: GetKind,
    reply: &dyn wz_session_core::reply_sink::ReplyView,
) -> Option<GetCall> {
    match tables.admit_reply(get, answers, reply) {
        wz_session_core::session_tables::ReplyAdmitted::Passed(call) => call.map(GetCall::new),
        wz_session_core::session_tables::ReplyAdmitted::Held
        | wz_session_core::session_tables::ReplyAdmitted::Dropped => None,
    }
}

/// The interest id of a snapshot's leg as the legs key it: the id the Interest carries on the
/// wire.
#[cfg(feature = "liveliness-get")]
pub(super) const fn snapshot_leg(interest_id: u64) -> wz_session_core::wire_id::RequestId {
    wz_session_core::wire_id::interest_id_as_read(interest_id)
}

/// The session's snapshots as the observer's fan of one face reads them: the engine hands every
/// reply, token and Final its faces read to the legs and the gets' rows itself, in both forms
/// (`Dispatch::dispatch_event_to`), so the fan hands them none; it only keeps a token that answers
/// a snapshot pending on that face from the liveliness subscribers.
#[cfg(feature = "liveliness-get")]
pub(super) struct SnapshotAsks<'a> {
    snapshots: &'a GetLegs<FaceId, PendingGetHandle, RowPolicy, SNAPSHOT_LEGS>,
    chain: LegChain,
}

#[cfg(feature = "liveliness-get")]
impl<'a> SnapshotAsks<'a> {
    /// The snapshots of `legs` pending on the face whose chain of them is `chain`.
    fn of(legs: &'a Legs, chain: LegChain) -> Self {
        Self {
            snapshots: &legs.snapshots,
            chain,
        }
    }
}

#[cfg(feature = "liveliness-get")]
impl wz_session_core::slot_observer::RequesterTables for SnapshotAsks<'_> {
    fn claims(&self, interest_id: u64) -> bool {
        self.snapshots
            .get_of(&self.chain, snapshot_leg(interest_id))
            .is_some()
    }

    fn dispatch_iteration_event<
        T: wz_session_core::bounded::Storage,
        O: wz_session_core::bounded::Storage,
    >(
        &mut self,
        _event: IterationEvent<'_, '_>,
        _peer_table: wz_session_core::wireexpr_resolve::MappingSpaces<'_, T, O>,
    ) {
    }

    fn dispatch_finals_of(&mut self, _event: IterationEvent<'_, '_>) {}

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
type FaceAsks<'a> = SnapshotAsks<'a>;
#[cfg(not(feature = "liveliness-get"))]
type FaceAsks<'a> = NoRequesters;

/// What a lent Push's sample borrows beside the frame and the face's peer, held by the walk that
/// hands it out (`pinned`).
#[cfg(not(wz_round))]
pub(super) type PeerRoom = wz_session_core::pubsub::LentRoom<RowPolicy>;

/// What [`Dispatch::lend_token`] read a peer's Declare as, under the session's lock, for the read
/// that hands it out with the lock let go of.
#[cfg(all(not(wz_round), feature = "liveliness"))]
pub(super) enum TokenLent {
    /// No token to hand: a declaration of another kind, or a face the session no longer holds.
    Nothing,
    /// An alive token answering the pending liveliness get this interest id names, its key
    /// written into the key the caller lent.
    #[cfg(feature = "liveliness-get")]
    Token(u64),
    /// A peer token bound or unbound in the face's peer table, what the liveliness subscribers
    /// are told of it written into the news the caller lent.
    News,
}

/// How a face reads its peer's Responses, a column of its row: its key gate and shared memory where
/// the session asks gets, nothing where it asks none.
#[cfg(feature = "query")]
pub(super) type Replies = wz_session_core::reply::ReplyReceive;
#[cfg(not(feature = "query"))]
pub(super) type Replies = ();

/// The session half of one face's row as this engine holds it: the session core's row
/// ([`wz_session_core::face_row::FaceRow`]) of the build's storage policy, its number, the life of
/// its link and the columns of what its peer wrote and what the session asked of it. Written where
/// its record holds it and never moved: a row can be many kilobytes.
pub(super) type FaceRow = wz_session_core::face_row::FaceRow<RowPolicy, Replies, FaceLegs>;

/// The heads of a face's chains of the session's get legs, a column of its row: one for its queries'
/// legs and, with `liveliness-get`, one for its snapshots'.
#[cfg(feature = "query")]
#[derive(Default)]
pub(super) struct FaceLegs {
    pub(super) queries: LegChain,
    #[cfg(feature = "liveliness-get")]
    pub(super) snapshots: LegChain,
}

/// See the form of a build that asks gets: a face of a build that asks none chains no leg.
#[cfg(not(feature = "query"))]
pub(super) type FaceLegs = ();

/// A face's row as its place of the face table holds it ([`FacePlace`]): the row itself, its set
/// columns written where the place lies as the face is made ([`Sets::make_set`], or the region's
/// at the open), its number and life after ([`FaceRow::write_face`]), and released where it lies as
/// the face goes ([`let_go_set`]).
#[repr(transparent)]
pub(super) struct RowHold(ManuallyDrop<FaceRow>);

impl RowHold {
    /// The place of the row the hold at `at` holds: what the face's maker writes the face's number
    /// and life into ([`FaceRow::write_face`]) once the set columns are made.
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
/// Where faces beside the dial role's come and go and the arena lends the rows' tables (the lent
/// form with `listen` or `group`), the row's peer is given back (`FaceRow::give_back`), which is
/// its tables' whole release (`PeerTables::forget_peer`), their rows lying in the place's span for
/// the next face's row, so no drop glue of the peer's tables is compiled, and its life is dropped.
/// Otherwise the row is dropped: where the tables take their memory on use its drop gives each
/// table's allocation back, and a build of the dial role's face alone gives no row back while it
/// runs.
///
/// # Safety
///
/// The row is not used, or released, again.
#[inline(never)]
unsafe fn let_go_set(row: &mut RowHold) {
    #[cfg(all(wz_lent, any(feature = "listen", feature = "group")))]
    {
        row.give_back();
        // SAFETY: the caller's contract: the life, whole, is not read again.
        unsafe { ptr::drop_in_place(&mut row.life) };
    }
    // SAFETY: the caller's contract.
    #[cfg(not(all(wz_lent, any(feature = "listen", feature = "group"))))]
    unsafe {
        ManuallyDrop::drop(&mut row.0)
    };
}

/// What a face's watchers are still to be told of it, a column of its place: its arrival and
/// departure not told yet, which the hand-out tells in the session's order of its faces' changes,
/// and whether the face went and its place is kept for its departure untold alone (`told`).
pub(super) struct Told {
    /// The face's arrival and departure its watchers are not told yet.
    #[cfg(feature = "connectivity")]
    pub(super) untold: wz_session_core::face_plane::Untold<wz_session_core::face::FaceLinkRow>,
    /// The face went: its place is kept for its departure untold alone, and holds no face any walk
    /// or lookup of the faces reads.
    #[cfg(feature = "connectivity")]
    pub(super) departed: bool,
}

impl Default for Told {
    /// Nothing told yet of a face that has just come, and the face has not gone.
    fn default() -> Self {
        Self {
            #[cfg(feature = "connectivity")]
            untold: wz_session_core::face_plane::Untold::new(),
            #[cfg(feature = "connectivity")]
            departed: false,
        }
    }
}

impl Told {
    /// Whether the face's place holds the departure of its lost link untold to the session's
    /// watchers of its faces.
    #[cfg(feature = "connectivity")]
    pub(super) fn owes_departure(&self) -> bool {
        self.untold.owes_departure()
    }

    /// Whether the face went, its place kept for its departure untold alone.
    fn departed(&self) -> bool {
        #[cfg(feature = "connectivity")]
        {
            self.departed
        }
        #[cfg(not(feature = "connectivity"))]
        {
            false
        }
    }
}

/// One place of the session's face table: the face's row and what its watchers are still to be
/// told of it.
pub(super) type FacePlace = wz_session_core::face_table::FacePlace<RowHold, Told>;

/// Where the places of the face table lie: a span of the session's arena for each place, lent at
/// the open and written by nothing until a face takes it.
#[cfg(wz_lent)]
pub(super) type FacePlaceStore = wz_session_core::face_table::Strided<FacePlace>;
/// See the lent form: an allocation of its own for each place, made at its first face.
#[cfg(wz_on_use)]
pub(super) type FacePlaceStore = wz_session_core::face_table::Allocated<FacePlace>;
/// See the lent form: the array of places the build's region lays out (`placed`).
#[cfg(not(any(wz_lent, wz_on_use)))]
pub(super) type FacePlaceStore = wz_session_core::face_table::Strided<FacePlace>;

/// The places the face table has at most.
#[cfg(any(wz_lent, wz_on_use))]
pub(super) const FACE_PLACES: usize = crate::arena::MAX_FACE_SETS;
/// See the forms that make their rows at run time: the region's one face.
#[cfg(not(any(wz_lent, wz_on_use)))]
pub(super) const FACE_PLACES: usize = FACE_SETS;

/// The session's table of its faces (`SessionParts::Faces`): each face's row by its place, the
/// kind of face each place holds, and what its watchers are still to be told. Found by the face's
/// place and id ([`HeldFace`]) by every dispatch, which reaches it through the face table's trait
/// ([`FaceSets`]), and by the link machine, which reads each face's life by its place.
#[cfg(not(feature = "group"))]
pub(super) type FaceTable =
    wz_session_core::face_table::FaceTable<FacePlace, FacePlaceStore, FACE_PLACES, Sets>;
/// See the form that joins no group: a group's members are the peers of the group's face, a row
/// of the table's peers each, as many as every group the plan counts holds members.
#[cfg(feature = "group")]
pub(super) type FaceTable = wz_session_core::face_table::FaceTable<
    FacePlace,
    FacePlaceStore,
    FACE_PLACES,
    Sets,
    wz_session_core::face_table::PeerRows<GROUP_PEERS, FACE_PLACES>,
>;

/// The rows of the peers of the face table: the members of every group the plan counts.
#[cfg(feature = "group")]
const GROUP_PEERS: usize = crate::arena::GROUP_FACES * wz_session_core::caps::MAX_GROUP_MEMBERS;

/// Write in `place` the place of face `id` of the face table: its row's set columns by `make_row`,
/// then the face's number and its life of `role` over `endpoints` endpoints counted in `times`,
/// which make the row whole, and nothing told of the face yet. Each column is written where the
/// place lies, so no frame holds the row.
///
/// # Safety
/// `make_row` writes the set columns of the row it is handed whole, or they lie written there
/// already (a region's row, written at the open), and nothing else reaches the place.
pub(super) unsafe fn make_place(
    place: &mut MaybeUninit<FacePlace>,
    id: FaceId,
    life: (LinkTimes, LinkRole, usize),
    make_row: impl FnOnce(&mut MaybeUninit<RowHold>),
) {
    let (times, role, endpoints) = life;
    let at = place.as_mut_ptr();
    // A column added to the place and not written below would be read uninitialised. This names
    // every column with no `..`, so adding one without naming it here does not compile.
    let _every_column_is_written = |place: &FacePlace| {
        let wz_session_core::face_table::FacePlace { row: _, told: _ } = place;
    };
    // SAFETY: the caller's contract; each column is written once through a pointer to it, the
    // row's set columns by `make_row` (a `MaybeUninit<T>` has the layout of `T`), then its number
    // and life by `write_face`, which make it whole.
    unsafe {
        let row = core::ptr::addr_of_mut!((*at).row);
        make_row(&mut *row.cast::<MaybeUninit<RowHold>>());
        FaceRow::write_face(RowHold::row_at(row), id, times, role, endpoints);
        core::ptr::addr_of_mut!((*at).told).write(Told::default());
    }
}

/// Whether the place `place` holds face `id` for it: a place kept for a departure untold holds
/// none.
fn holds(place: &FacePlace, id: FaceId) -> bool {
    !place.told.departed() && place.row.id == id
}

/// The face table as a dispatch reaches it ([`FaceSets`]): each face's row at its place, where the
/// place holds that face and was not kept for its departure untold.
impl FaceSets for FaceTable {
    #[cfg(any(
        feature = "query",
        feature = "liveliness",
        feature = "declarations-synced-event",
        not(wz_round)
    ))]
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

    fn split_with(
        &mut self,
        face: HeldFace,
        with: &mut dyn FnMut(&mut FaceRow, &dyn OtherSets),
    ) -> bool {
        let Some((place, beside)) = self.split_mut(face.at()) else {
            return false;
        };
        if !holds(place, face.id()) {
            return false;
        }
        // A build that adds no face holds none beside the dial role's, and its verdicts count none.
        #[cfg(any(feature = "listen", feature = "group"))]
        let beside = BesideSets(beside);
        #[cfg(not(any(feature = "listen", feature = "group")))]
        let beside = {
            let _ = beside;
            NoOtherSets
        };
        with(&mut place.row, &beside);
        true
    }

    fn held(&self, id: FaceId) -> HeldFace {
        let at = self
            .taken()
            .find(|(at, _)| self.get(*at).is_some_and(|place| holds(place, id)))
            .map(|(at, _)| at);
        HeldFace::new(at.unwrap_or(usize::MAX), id)
    }

    fn each(&self, each: &mut dyn FnMut(FaceId, &FaceRow)) {
        for (at, _) in self.taken() {
            if let Some(place) = self.get(at).filter(|place| !place.told.departed()) {
                each(place.row.id, &place.row);
            }
        }
    }

    #[cfg(feature = "liveliness")]
    fn each_mut(&mut self, each: &mut dyn FnMut(FaceId, &mut FaceRow) -> bool) {
        for at in 0..self.places() {
            if let Some(place) = self.get_mut(at).filter(|place| !place.told.departed()) {
                if !each(place.row.id, &mut place.row) {
                    return;
                }
            }
        }
    }
}

/// The places a face table holds beside a split one, as a dispatch's verdicts read their rows.
#[cfg(any(feature = "listen", feature = "group"))]
struct BesideSets<'a>(
    wz_session_core::face_table::Beside<'a, FacePlace, FacePlaceStore, FACE_PLACES>,
);

#[cfg(any(feature = "listen", feature = "group"))]
impl OtherSets for BesideSets<'_> {
    fn any(&self, holds: &mut dyn FnMut(&FaceRow) -> bool) -> bool {
        self.0
            .clone()
            .filter(|place| !place.told.departed())
            .any(|place| holds(&place.row))
    }
}

/// The face table as a dispatch reaches it: each face's row at its place, found by the face's place
/// and id ([`HeldFace`]), and the faces held beside it. A face whose place is kept for its
/// departure untold holds no row any walk or lookup reads.
pub(super) trait FaceSets {
    /// The set of the face `face` names, while that face holds its place: read by the gets' legs
    /// (`query`), the tokens' history (`liveliness`), the synced event and the direct read's key
    /// gate (`not(wz_round)`), and by no build of the round with none of them.
    #[cfg(any(
        feature = "query",
        feature = "liveliness",
        feature = "declarations-synced-event",
        not(wz_round)
    ))]
    fn set(&self, face: HeldFace) -> Option<&FaceRow>;

    /// The set of the face `face` names, to write, while that face holds its place.
    fn set_mut(&mut self, face: HeldFace) -> Option<&mut FaceRow>;

    /// Hand `with` the set of the face `face` names, to write, and the sets of the other faces
    /// the table holds, to read: whether that face holds its place, `with` not run where not.
    fn split_with(
        &mut self,
        face: HeldFace,
        with: &mut dyn FnMut(&mut FaceRow, &dyn OtherSets),
    ) -> bool;

    /// The key face `id` is found by while the table holds it: one that finds no set for a face it
    /// does not hold.
    fn held(&self, id: FaceId) -> HeldFace;

    /// Hand `each` the set of every face the table holds, with the face's id, in the order of
    /// their places, the dial role's first.
    fn each(&self, each: &mut dyn FnMut(FaceId, &FaceRow));

    /// [`Self::each`], to write each set, until `each` answers `false`: what a lost link's tokens
    /// take, which a build without liveliness takes nothing by.
    #[cfg(feature = "liveliness")]
    fn each_mut(&mut self, each: &mut dyn FnMut(FaceId, &mut FaceRow) -> bool);
}

/// The sets of the faces held beside the one a call acts on, which the matching verdicts of that
/// call count: the face table's rows but the caller's.
pub(super) trait OtherSets {
    /// Whether `holds` answers `true` of any of the sets.
    // Counted only by a build that adds faces (`Others`): one of the dial role's face alone has
    // no face beside the caller's, and its verdicts read none.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn any(&self, holds: &mut dyn FnMut(&FaceRow) -> bool) -> bool;
}

/// The sets beside a call in a build that adds no face: the dial role's face is the only one the
/// table holds, so there are none.
#[cfg(not(any(feature = "listen", feature = "group")))]
pub(super) struct NoOtherSets;

#[cfg(not(any(feature = "listen", feature = "group")))]
impl OtherSets for NoOtherSets {}

/// The faces other than the one a call acts on, as the session core's verdicts read them
/// ([`OtherSets`]).
#[cfg(any(feature = "listen", feature = "group"))]
pub(super) struct Others<'a>(&'a dyn OtherSets);

#[cfg(any(feature = "listen", feature = "group"))]
impl OtherPeers for Others<'_> {
    fn subscribes(
        &self,
        criterion: &wz_session_core::declare::subscriber::PublisherCriterion,
    ) -> bool {
        self.0
            .any(&mut |face| face.peer.remote_subscribers.has_matching_for(criterion))
    }

    // Without a querier or a queryable the faces hold no queryable a peer declared, and the
    // trait's own answer (none) is this engine's.
    #[cfg(any(feature = "query", feature = "queryable"))]
    fn answers(&self, criterion: &wz_session_core::declare::queryable::QuerierCriterion) -> bool {
        self.0
            .any(&mut |face| face.peer.remote_queryables.has_matching_for(criterion))
    }
}

/// The other faces of a call, as the verdicts of a build that adds faces count them.
#[cfg(any(feature = "listen", feature = "group"))]
type OtherFaces<'a> = Others<'a>;

/// See the form of a build that adds faces: a session of its dial role's face alone has no face
/// beside the caller's, and its verdicts count none.
#[cfg(not(any(feature = "listen", feature = "group")))]
type OtherFaces<'a> = NoOtherPeers;

/// The other faces `others` names, as the verdicts of this build count them.
#[cfg(any(feature = "listen", feature = "group"))]
#[inline(always)]
fn others_of(others: &dyn OtherSets) -> OtherFaces<'_> {
    Others(others)
}

/// See the form of a build that adds faces.
#[cfg(not(any(feature = "listen", feature = "group")))]
#[inline(always)]
fn others_of(_others: &dyn OtherSets) -> OtherFaces<'_> {
    NoOtherPeers
}

// What builds each face's set where its record lies, in the forms whose tables the session makes
// at run time.
#[cfg(any(wz_lent, wz_on_use))]
mod sets;
// The registry's and each set's descriptions, read by the forms that lay their tables out at the
// open: the region's and the plan's.
#[cfg(not(wz_on_use))]
mod described;
// What the arena's plan counts of the registry and of a set, by the part of its report: the lines
// of the same descriptions the open walks.
#[cfg(all(feature = "query", wz_lent))]
pub(crate) use described::leg_bytes;
#[cfg(wz_lent)]
pub(crate) use described::{registry_bytes, registry_row_bytes, set_peer_bytes};
// What the faces that went owe the liveliness subscribers, kept by a build that adds faces.
#[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
mod owed;
// The registry made by value, its tables counted at the open, where they take their memory at
// their first row.
#[cfg(wz_on_use)]
mod counted;
#[cfg(not(any(wz_lent, wz_on_use)))]
pub(crate) mod placed;

/// The faces a session whose shape the build fixes holds: the dial role's alone, a build of that
/// form taking no face beside it (`listen` and `group` each lend their tables, `wz_lent`). What
/// its region keeps that face's set and a place of each face's room for (`RegistryRegion`,
/// `StatePlaces`).
#[cfg(not(any(wz_lent, wz_on_use)))]
pub(in crate::engine) const FACE_SETS: usize = 1;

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

/// Where a liveliness subscriber's history stands ([`next_history_token`]): the face
/// whose peer's tokens it reads now, by id, and the last token handed from them.
#[cfg(feature = "liveliness")]
#[derive(Clone, Copy, Default)]
pub(super) struct HistoryCursor {
    face: Option<FaceId>,
    after: Option<u64>,
}

/// The place of the session's own gets that its own queryables answer, which no face owns: a
/// get's leg to them outlives every link.
#[cfg(feature = "local-queryable")]
pub(super) const LOCAL_FACE: FaceId = u64::MAX;

/// Whether `id` names the session's own queryables, which no face is: never in a build that
/// answers none of its own gets.
#[cfg(all(feature = "query", any(feature = "listen", feature = "group")))]
const fn is_local(id: FaceId) -> bool {
    #[cfg(feature = "local-queryable")]
    {
        id == LOCAL_FACE
    }
    #[cfg(not(feature = "local-queryable"))]
    {
        let _ = id;
        false
    }
}

/// What the application's tables hold on this engine: the heap profile's registrations, but for
/// the session's own subscribers and queryables, which are rows of the session's one table set,
/// each row's callback the engine's whole record of it ([`SubscriberRow`], the queryable's row),
/// not a closure over the engine's own.
pub(super) struct CoopSinks;

impl ObserverSinks for CoopSinks {
    type Subscriber = SubscriberRow;
    type SubscriberId = wz_session_core::session_tables::SubscriberHandle;
    type QueryableId = wz_session_core::session_tables::QueryableHandle;
    type LivelinessSubscriber =
        <super::CoopRows as wz_session_core::session_tables::RowCallbacks>::LivelinessSubscriber;
    type LivelinessSubscriberId = wz_session_core::session_tables::LivelinessSubscriberHandle;
    type Delivery = RoundDelivery;
    type Tables<P: wz_session_core::bounded::Storage> =
        wz_session_core::session_tables::SessionTables<super::CoopRows, P>;
    type Queryable = <super::CoopRows as wz_session_core::session_tables::RowCallbacks>::Queryable;
    // The program's watches of what the peers declare are the only observers this engine installs
    // (`decl_watch`), each held in its row of an observer list; a build without them holds none,
    // so its observer lists are of a sink that cannot be made and hold nothing to drop or free.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    type Declared = WatchObserver;
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    type Undeclared = WatchObserver;
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    type Declared = NoSink;
    #[cfg(not(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )))]
    type Undeclared = NoSink;
}

/// The sink of the application layer's own matching watches, which this engine registers none
/// in: its matching listeners are rows of the session's tables, read after the lock's turns
/// (`SessionTables::next_matching_change`), so no value of it is ever made and its watch lists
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
pub(super) type App = SlotObserverOf<CoopSinks, RowPolicy, NoWatch>;

/// The application's half of the session as its state holds it ([`App`]): a field of the state
/// of its own, dropped after the faces' records, whose sets read the keys it holds, and before
/// the state's other parts. The engine is generic over its links, so the crate that names
/// them drops the state, and a type's drop glue is instantiated anew in every crate that drops it:
/// the application's tables, the most of that glue, are let go of by one body of this crate instead
/// ([`let_go`]). A `Drop` of the hold alone would not do it: the glue of its field would still
/// follow it in the dropping crate, so the tables are held in `ManuallyDrop`.
pub(super) struct AppHold {
    app: ManuallyDrop<App>,
}

impl AppHold {
    /// The hold of `app`, made by value.
    #[cfg(wz_on_use)]
    pub(super) fn new(app: App) -> Self {
        Self {
            app: ManuallyDrop::new(app),
        }
    }

    /// The application's half of no rows, its tables made rowless, before a walk of its
    /// description lends them their rows (`PartsAt::init`).
    #[cfg(wz_lent)]
    fn rowless() -> Self {
        Self {
            app: ManuallyDrop::new(App::over(CoopTables::rowless())),
        }
    }
}

impl core::ops::Deref for AppHold {
    type Target = App;

    fn deref(&self) -> &App {
        &self.app
    }
}

impl core::ops::DerefMut for AppHold {
    fn deref_mut(&mut self) -> &mut App {
        &mut self.app
    }
}

impl Drop for AppHold {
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
pub(super) struct Dispatch<'a> {
    /// The session's state.
    pub(super) state: &'a mut super::SessionState,
}

impl<'a> Dispatch<'a> {
    /// The dispatch of the session's state `state`.
    pub(super) fn over(state: &'a mut super::SessionState) -> Self {
        Self { state }
    }
}

/// What a write filter's verdict and a matching listener's are read off: every face's peer's
/// declarations, as the face table holds them, each search of them counted for the tests
/// (`DispatchCounts::peer_looks`).
pub(super) struct Peers<'a> {
    /// The count of the faces' writes the verdicts read off them hold at.
    matching: &'a MatchingRead,
    faces: &'a dyn FaceSets,
    /// Where the tests count each search.
    #[cfg(test)]
    looks: &'a core::cell::Cell<usize>,
}

impl<'a> Peers<'a> {
    /// What the peers of the faces the session's state `state` holds declared, read at its count of
    /// the faces' writes.
    pub(super) fn of(state: &'a super::SessionState) -> Self {
        Self {
            matching: &state.matching,
            faces: &state.faces,
            #[cfg(test)]
            looks: &state.delivery.counts.peer_looks,
        }
    }
}

impl PeerDeclarations for Peers<'_> {
    fn declares(&self, plane: Plane, key: &str) -> bool {
        #[cfg(test)]
        self.looks.set(self.looks.get() + 1);
        faces_declare(self.faces, plane, key)
    }

    fn written(&self) -> u64 {
        self.matching.written()
    }
}

/// Whether any face `faces` holds has a peer that declared what `plane` counts on `keyexpr`: a
/// subscriber, or a queryable (a complete one where the plane requires it). Asked from the borrowed
/// key: a poll builds no criterion.
fn faces_declare(faces: &dyn FaceSets, plane: Plane, keyexpr: &str) -> bool {
    let mut declared = false;
    faces.each(&mut |_, face| {
        declared = declared
            || match plane {
                Plane::Subscribers => face.peer.remote_subscribers.has_matching(keyexpr),
                #[cfg(any(feature = "query", feature = "queryable"))]
                Plane::Queryables { complete_required } => face
                    .peer
                    .remote_queryables
                    .answers_query(keyexpr, complete_required),
                // A build without a querier or a queryable holds no queryable a peer declared.
                #[cfg(not(any(feature = "query", feature = "queryable")))]
                Plane::Queryables { .. } => false,
            };
    });
    declared
}

/// What the read takes of a face's records itself, ahead of the face's dispatch, in a build whose
/// read steps its one link itself: every query of the link, handed to the queryables (`queries`)
/// with queryables, and every peer token, handed to the liveliness subscribers (`tokens`) with
/// liveliness. A build without leaves them to their planes, which hand them through the round.
const READ_TAKES: TakenAhead = TakenAhead {
    queries: cfg!(all(feature = "queryable", not(wz_round))),
    tokens: cfg!(all(feature = "liveliness", not(wz_round))),
    declares: false,
};

/// What the read takes of a copied frame's records itself, ahead of the frame's other planes
/// (`Planes::BesideSubscribers`): what it takes of a lent record, and, with the declaration
/// watches, every Declare, dispatched one message at a time (`Dispatch::dispatch_declare_message`)
/// so the watches' room is handed out before the next message fills it.
#[cfg(not(wz_round))]
const COPIED_TAKES: TakenAhead = TakenAhead {
    declares: cfg!(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )),
    ..READ_TAKES
};

/// The planes of the application layer a dispatch of a face's event reaches.
#[derive(Clone, Copy)]
pub(super) enum Planes {
    /// Every plane.
    All,
    /// Every plane but the subscribers' and the pending gets' replies, whose side of each of the
    /// event's records the caller took itself, in their order
    /// (`Dispatch::take_subscriber_record`, `Dispatch::take_reply`).
    #[cfg(not(wz_round))]
    BesideSubscribers,
}

/// What the tests count of the dispatches of the faces' records and of the searches of what the
/// peers declared: held by the session's delivery (`RoundDelivery::counts`), which every dispatch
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
    #[cfg(all(test, feature = "std"))]
    pushes: (usize, usize, usize),
    /// The lent Responses and ResponseFinals handed to the pending gets alone
    /// (`Dispatch::dispatch_reply`): what a test of a reply's dispatch counts.
    #[cfg(all(test, feature = "std", feature = "query"))]
    replies_alone: usize,
    /// How often a run of Pushes was drained before a later record of its own frame
    /// (`Self::count_drain_within_frame`): what tells a test that a Push and the record after it
    /// came in one frame.
    #[cfg(all(test, feature = "std", feature = "queryable"))]
    drains_within_frames: usize,
    /// How often what a face's peer is owed was settled outside the dispatch of a record
    /// (`settle_set`): what a test of what a reply owes counts.
    #[cfg(all(test, feature = "std", feature = "query"))]
    settles: usize,
}

#[cfg(test)]
impl DispatchCounts {
    /// How often what the peers declared was searched.
    #[cfg(feature = "std")]
    pub(super) fn peer_looks(&self) -> usize {
        self.peer_looks.get()
    }

    /// The lent Pushes handed to the subscribers' plane alone, the face lookups their dispatches
    /// and drains made, and the lent Pushes the fan over every plane was handed.
    #[cfg(feature = "std")]
    pub(super) fn push_dispatches(&self) -> (usize, usize, usize) {
        self.pushes
    }

    /// The lent Responses and ResponseFinals handed to the pending gets alone.
    #[cfg(all(feature = "std", feature = "query"))]
    pub(super) fn reply_dispatches(&self) -> usize {
        self.replies_alone
    }

    /// One more run of Pushes drained before a later record of its own frame.
    #[cfg(all(feature = "std", feature = "queryable"))]
    pub(super) fn count_drain_within_frame(&mut self) {
        self.drains_within_frames += 1;
    }

    /// How often a run of Pushes was drained before a later record of its own frame.
    #[cfg(all(feature = "std", feature = "queryable"))]
    pub(super) fn drains_within_frames(&self) -> usize {
        self.drains_within_frames
    }

    /// How often what a face's peer is owed was settled outside the dispatch of a record.
    #[cfg(all(feature = "std", feature = "query"))]
    pub(super) fn settles(&self) -> usize {
        self.settles
    }

    /// One more lent Push handed to the subscribers' plane alone, the face lookups since
    /// `looked` its own.
    #[cfg(feature = "std")]
    pub(super) fn counted_push(&mut self, looked: u64) {
        let lookups = usize::try_from(self.face_lookups.wrapping_sub(looked)).unwrap_or(usize::MAX);
        self.pushes.0 += 1;
        self.pushes.1 += lookups;
    }

    /// How often a face's tables were looked up since the open: what a lent Push's count of its
    /// lookups starts from (`Self::counted_push`).
    #[cfg(all(feature = "std", not(wz_round)))]
    pub(super) fn lookups(&self) -> u64 {
        self.face_lookups
    }
}

/// What a pass of the session's tasks lends the dispatch of its links and groups (`RegistryLend`):
/// the session's state, its table of faces among it.
#[cfg(wz_round)]
pub(super) struct Registered {
    state: NonNull<super::SessionState>,
}

#[cfg(wz_round)]
impl Registered {
    /// The session's state `state`, lent.
    ///
    /// # Safety
    /// The borrow stands for as long as the value handed back is used, and nothing else reaches the
    /// state meanwhile: it is made for the length of a lend (`StepLend::lend_for`) from a borrow
    /// its maker holds across it.
    pub(super) unsafe fn over(state: &mut super::SessionState) -> Self {
        Self {
            state: NonNull::from(state),
        }
    }

    /// The state, as one dispatch's.
    pub(super) fn parts(&mut self) -> Dispatch<'_> {
        // SAFETY: the pointer is of a borrow that stands while the value is used and that nothing
        // else reaches (`Self::over`), lent once here, borrowed as this value is.
        unsafe { Dispatch::over(self.state.as_mut()) }
    }
}

/// What a session's plan counts for its parts (`PartsAt::init`): the rows of the
/// application's tables, those of the legs of the session's gets, and those of each face's peer's
/// tables with how many faces the session holds at once.
#[cfg(wz_lent)]
pub(super) struct RegistryRows {
    pub(super) app: wz_session_core::session_tables::TableRows,
    pub(super) gets: GetTables,
    pub(super) peers: FacePeers,
}

/// Where the parts of the session's state its one walk lends are written (`Self::init`): the
/// application's half, the legs of the gets where the session asks them, what the faces that went
/// owe, and the session's table of faces with what builds each face's row.
#[cfg(wz_lent)]
pub(super) struct PartsAt {
    pub(super) app: NonNull<AppHold>,
    #[cfg(feature = "query")]
    pub(super) gets: NonNull<Legs>,
    pub(super) departed: NonNull<Departed>,
    pub(super) faces: NonNull<FaceTable>,
}

#[cfg(wz_lent)]
impl PartsAt {
    /// A session that holds nothing and has been told nothing: each of its parts written at its
    /// place, their tables held to the session limits its open resolved and lent from `arena`: the
    /// pools of what the peers write, `rows.peers` counting them; the span of each place a face's
    /// set is lent its rows from as the face is made (`sets::SetSource`), which the state holds as
    /// its sets' part (`SessionParts::Sets`); every table of the parts, by one walk of each one's
    /// description (`described`), the application's of `rows.app`, the departed part's of the
    /// tokens owed by the faces that went, and, where the session asks gets, the legs' of them,
    /// which the state holds as its gets' part (`SessionParts::Gets`). What the peers declare
    /// keeps its keys in `keys`, the session's key arena, as the session's own declarations
    /// do. Refused when the arena has not the rows, which one reserved by the plan that counts them
    /// always has, or when `limits` admit more declaration watchers than the build.
    ///
    /// Each part is written at its place from the value it is made of, so none is built in a frame
    /// and moved to where it is kept; their tables are then lent their rows there
    /// (`Self::lend_rows`). Refused, nothing is left at any place: a refusal of the rows lets go of
    /// each written there, with what it was lent.
    ///
    /// # Safety
    /// Each place of `self` is aligned and valid for writes of the part it names, which nothing
    /// else reaches during the call. On `Ok` a whole one lies at each, the caller's to drop.
    #[cfg(wz_lent)]
    pub(super) unsafe fn init(
        self,
        limits: &SessionLimits,
        arena: &mut Arena,
        keys: KeySpace,
        rows: RegistryRows,
    ) -> Result<(), LendRefused> {
        // The rows each line of the descriptions is lent: the application's tables' and lists',
        // the legs of the session's gets, and a table owed for each row of the session's pool of
        // its peers' tokens.
        let counts = super::CoopTables::row_counts(&rows.app)
            .and(&App::list_counts(limits)?)
            .and(&rows.gets.legs().counts())
            .with(RowCount::OwedTokens, rows.peers.owed_tokens());
        // The session's pools of what its peers write, which each face's tables find through the
        // key arena's directory.
        lend_peer_pools(arena, keys, rows.peers.pools)?;
        // The span each place's set is lent its rows from, reserved here and written by nothing
        // until a face first takes the place: on a host the pages of the places no face took stay
        // unresident. Every span an arena lends starts on one alignment, so the order the open
        // lends them in moves none of the bytes the plan counts.
        let sets = sets::SetSource::reserved(arena, keys, &rows.peers, *limits)?;
        // The places of the session's table of faces: a span of one place's row and told column for
        // each, written by nothing until a face takes the place.
        let places = wz_session_core::face_table::Strided::lent(arena, rows.peers.sets(), 0)?;
        let PartsAt {
            app: app_at,
            #[cfg(feature = "query")]
                gets: gets_at,
            departed: departed_at,
            faces: faces_at,
        } = self;
        // SAFETY: the caller's: each place of `self` is aligned and valid for writes, which nothing
        // else reaches, so the place of each field is too; each is written once below, whole,
        // before any is read, each table of no rows, as their descriptions describe them to the
        // lend.
        unsafe {
            app_at.as_ptr().write(AppHold::rowless());
            #[cfg(feature = "query")]
            gets_at.as_ptr().write(Legs::default());
            departed_at.as_ptr().write(Departed::rowless());
            faces_at
                .as_ptr()
                .write(FaceTable::made_by(places, Sets::of(sets)));
        }
        // SAFETY: each lies whole at its place, written above, and nothing else reaches any.
        let (app, departed) = unsafe { (&mut *app_at.as_ptr(), &mut *departed_at.as_ptr()) };
        // SAFETY: as the two's.
        #[cfg(feature = "query")]
        let gets = unsafe { &mut *gets_at.as_ptr() };
        let lent = Self::lend_rows(
            app,
            departed,
            #[cfg(feature = "query")]
            gets,
            arena,
            keys,
            &counts,
        );
        if lent.is_ok() {
            app.tables.limit_to(&rows.app);
            app.limit_to(limits);
        } else {
            // SAFETY: each lies whole at its place and nothing reads it after this: refused, each
            // is let go of where it lies, with every row it was lent, the application's half first
            // as the session's state lets it go, so nothing is left there.
            unsafe {
                ptr::drop_in_place(app_at.as_ptr());
                #[cfg(feature = "query")]
                ptr::drop_in_place(gets_at.as_ptr());
                ptr::drop_in_place(departed_at.as_ptr());
                ptr::drop_in_place(faces_at.as_ptr());
            }
        }
        lent
    }

    /// Lend the tables of the application's half, of what the faces that went owe and of the legs
    /// of the gets written rowless here the rows of their descriptions (`counts`), one walk of each in that
    /// order from one lender. Lent whole and given up whole: a refused table leaves the ones after
    /// it rowless, and `Self::init` lets go of each with what it was lent.
    #[cfg(wz_lent)]
    #[inline(always)]
    fn lend_rows(
        app: &mut AppHold,
        departed: &mut Departed,
        #[cfg(feature = "query")] gets: &mut Legs,
        arena: &mut Arena,
        keys: KeySpace,
        counts: &wz_session_core::bounded::RowCounts,
    ) -> Result<(), LendRefused> {
        let mut lend = TableLender::new(arena);
        // SAFETY: each description is its type's own (`AppHold::places`, `Departed::places`,
        // `described::legs_places`): each line names a table of the value at its base, which
        // holds no value (each written of no rows by `Self::init`), and states the bytes of its
        // rows, and each key line a table's handle to the key arena, which holds no key; no value is reached by
        // anything else during the call, and `keys` is the session's, which outlives them all.
        unsafe {
            lend_region(
                NonNull::from(&mut *app).cast::<u8>(),
                keys,
                &AppHold::LINES,
                counts,
                &mut lend,
            );
            lend_region(
                NonNull::from(&mut *departed).cast::<u8>(),
                keys,
                &Departed::LINES,
                counts,
                &mut lend,
            );
            #[cfg(feature = "query")]
            lend_region(
                NonNull::from(&mut *gets).cast::<u8>(),
                keys,
                &described::LEGS_LINES,
                counts,
                &mut lend,
            );
        }
        lend.finish()
    }
}

/// What the in-place receive cost the peers of every face `faces` holds, summed: among it each key
/// past the row a face composes keys in, refused where it lay.
pub(super) fn in_place_fallbacks(
    faces: &dyn FaceSets,
) -> wz_session_core::pubsub::InPlaceFallbacks {
    let mut sum = wz_session_core::pubsub::InPlaceFallbacks::default();
    faces.each(&mut |_, face| {
        sum = core::mem::take(&mut sum).plus(face.peer.subscribers.in_place_fallbacks());
    });
    sum
}

/// The set of face `face` in `faces`, looked up to be handed out: counted as a write of the face's
/// peer tables where the caller may change what its peer declared (`written`), and, for the tests,
/// as a lookup either way (`counts`).
fn face_set<'f>(
    #[cfg(all(test, feature = "std"))] counts: &mut DispatchCounts,
    matching: &MatchingRead,
    faces: &'f mut dyn FaceSets,
    face: HeldFace,
    written: bool,
) -> Option<&'f mut FaceRow> {
    if written {
        matching.wrote();
    }
    #[cfg(all(test, feature = "std"))]
    {
        counts.face_lookups += 1;
    }
    faces.set_mut(face)
}

/// Whether a leg of a get may be held on the face `id` names: a face `faces` holds, or the
/// session's own queryables for `LOCAL_FACE`. Holding or forgetting a leg is not a write of the
/// face's peer tables (`MatchingRead::written`): a leg is the session's own ask, which no answer
/// read off the peers' declarations depends on, so it owes neither the session's bookkeeping, nor
/// a read of the matching listeners, nor a new send epoch; its deadline owes the bookkeeping by
/// time instead (`Ledger::owe_leg_due`).
#[cfg(feature = "query")]
pub(super) fn asks(faces: &dyn FaceSets, id: FaceId) -> bool {
    wz_session_core::get_legs::asks(faces, id)
}

impl Departed {
    /// The tables of `face` go with it: what they still owe the liveliness subscribers is kept
    /// apart here (`Self::owe_tokens_of`), and the face's record, which holds them, lets them go
    /// when its caller drops it; the face's loss ended its legs on their gets' rows, and any left
    /// in the state's `legs` go with it. The dial role's face is never removed.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(super) fn remove_face(
        &mut self,
        #[cfg(feature = "query")] legs: &mut Legs,
        matching: &MatchingRead,
        faces: &mut dyn FaceSets,
        face: HeldFace,
    ) {
        if face.id == DIAL_FACE {
            return;
        }
        matching.wrote();
        #[cfg(feature = "query")]
        legs.let_go_of(|id| id == face.id);
        #[cfg(feature = "liveliness")]
        if let Some(set) = faces.set_mut(face) {
            self.owe_tokens_of(set, face.id);
        }
        #[cfg(not(feature = "liveliness"))]
        let _ = faces;
    }

    /// The tables of `face` go with the face as [`Self::remove_face`] takes them, its legs with
    /// them, given back where they lie, its record keeping its place for its departure, which its
    /// watchers are not told yet. Only a face taken besides the dial (`listen`) departs.
    #[cfg(all(feature = "connectivity", feature = "listen"))]
    pub(super) fn depart(
        &mut self,
        #[cfg(feature = "query")] legs: &mut Legs,
        matching: &MatchingRead,
        faces: &mut dyn FaceSets,
        face: HeldFace,
    ) {
        if face.id == DIAL_FACE {
            return;
        }
        matching.wrote();
        #[cfg(feature = "query")]
        legs.let_go_of(|id| id == face.id);
        if let Some(set) = faces.set_mut(face) {
            #[cfg(feature = "liveliness")]
            self.owe_tokens_of(set, face.id);
            set.give_back();
        }
    }

    /// Every face but the dial role's went with its record, its tables with it: nothing they owed is
    /// owed any more, and the legs on them in the state's `legs` go; the dial role's and the
    /// session's own stay.
    pub(super) fn faces_ended(
        &mut self,
        #[cfg(all(feature = "query", any(feature = "listen", feature = "group")))] legs: &mut Legs,
        matching: &MatchingRead,
    ) {
        matching.wrote();
        #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
        self.owed.clear();
        #[cfg(all(feature = "query", any(feature = "listen", feature = "group")))]
        legs.let_go_of(|id| id != DIAL_FACE && !is_local(id));
    }
}

/// Whether the peer of face `face` has ended its initial declarations since its link came up.
#[cfg(feature = "declarations-synced-event")]
fn declarations_final(faces: &dyn FaceSets, face: HeldFace) -> bool {
    faces
        .set(face)
        .is_some_and(|face| face.peer.remote_subscribers.initial_declarations_final())
}

/// The `Final`s the queries of face `face` owe its peer, each with the QoS of its query, taken so
/// the caller sends them once the last callback that may still answer has.
// Out of line: its callers are compiled once for each kind of face (a link's records and a
// group's), and the face's lookup and the stage's move are the same for every kind.
#[cfg(feature = "queryable")]
#[inline(never)]
pub(super) fn take_pending_final_rids(
    matching: &MatchingRead,
    faces: &mut dyn FaceSets,
    face: HeldFace,
) -> FinalStage<Static> {
    matching.wrote();
    faces
        .set_mut(face)
        .map(|set| set.peer.finals.take_owed())
        .unwrap_or_default()
}

/// The row of the image's allowance the session found for face `face`'s peer
/// (`SubscriberPeer::class`): what the key gate is asked with of a message that peer sent, as the
/// face's own dispatch asks it. `None` for a peer the image does not declare, and for a face
/// `faces` no longer holds.
#[cfg(not(wz_round))]
pub(super) fn peer_class(
    faces: &dyn FaceSets,
    face: HeldFace,
) -> Option<wz_session_core::key_gate::ClassId> {
    faces.set(face)?.peer.subscribers.class()
}

/// What a dispatch of one face does with the parts [`Dispatch::with_face`] hands it: the
/// application's part, the delivery, the face's set, what the observer's fan reads of the session's
/// gets on that face and the sets of the faces beside it.
type WithFace<'w> =
    dyn FnMut(&mut App, &mut RoundDelivery, &mut FaceRow, &mut FaceAsks<'_>, &dyn OtherSets) + 'w;

impl Dispatch<'_> {
    /// What the declaration watches are told after a dispatch of face `face`: that its peer ended
    /// its initial declarations, when it had not before the dispatch (`was_final`) and has now,
    /// and that what they are told next is a group's until a link's frame says otherwise, so a
    /// group's members are never told as a link's peer.
    #[inline(always)]
    fn tell_watches_after(
        &self,
        face: HeldFace,
        #[cfg(feature = "declarations-synced-event")] was_final: bool,
    ) {
        #[cfg(feature = "declarations-synced-event")]
        if !was_final && declarations_final(&self.state.faces, face) {
            #[cfg(wz_round)]
            // SAFETY: a face's frame is dispatched under the session's lock.
            unsafe {
                self.state.decl_watches.heard_synced()
            };
            #[cfg(not(wz_round))]
            self.state.decl_watches.heard_synced();
        }
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        self.state.decl_watches.heard_all();
        // Read only where the build has watches, and `face` only with the synced event.
        let _ = (&self.state.decl_watches, face);
    }

    /// The next [`Self::dispatch_event_to`] is of a link whose peer's zid `peer` reads: what
    /// the watches are told of it is held as that peer's events (`DeclWatches::hear_link`). A
    /// group's dispatch says nothing, and what it tells is held for no one.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    pub(super) fn hear_decl_link(
        &self,
        peer: impl FnOnce() -> Option<wz_session_core::session_zid::SessionZid>,
    ) {
        self.state.decl_watches.hear_link(peer);
    }

    /// Hand `with` the application's part, the delivery, the set of face `face` in the face table,
    /// what the observer's fan reads of the session's gets on that face (`FaceAsks`) and the sets
    /// of the faces beside it, looked up as `face_set` looks a set up: whether the face
    /// table holds the face, `with` not run where not.
    ///
    /// One body for every plane's dispatch: its work is the face table's lookup and a call through
    /// `with`, already out of line, so a copy at each caller repeated the lookup and nothing more.
    #[inline(never)]
    fn with_face(&mut self, face: HeldFace, written: bool, with: &mut WithFace<'_>) -> bool {
        if written {
            self.state.matching.wrote();
        }
        #[cfg(all(test, feature = "std"))]
        {
            self.state.delivery.counts.face_lookups += 1;
        }
        let SessionState {
            faces,
            app,
            #[cfg(feature = "liveliness-get")]
            gets,
            delivery,
            ..
        } = &mut *self.state;
        let app: &mut App = app;
        #[cfg(feature = "liveliness-get")]
        let legs: &Legs = gets;
        faces.split_with(face, &mut |set, others| {
            #[cfg(feature = "liveliness-get")]
            let mut asks = SnapshotAsks::of(legs, set.legs.snapshots);
            #[cfg(not(feature = "liveliness-get"))]
            let mut asks = NoRequesters;
            with(app, delivery, set, &mut asks, others)
        })
    }

    /// What a lost link of face `id` takes with it: what its peer declared, the gets asked of it,
    /// each leg on it ended on its get's row (`SessionTables::end_leg`) as its peer can send no
    /// Final now, the last leg of a get ending it answered, which the delivery after the hold hands
    /// out; and its peer's tokens, retracted as the round of deliveries takes each, the rest owed.
    /// The face's tables keep their rows for the link that comes up next.
    pub(super) fn lose_face(&mut self, id: FaceId) {
        self.flush_declarations_on_link_loss(id);
        #[cfg(feature = "query")]
        if let Some(legs) = face_legs(&mut self.state.faces, id) {
            let tables = &mut self.state.app.tables;
            self.state.gets.end_every_leg_of(legs, |get| {
                // A get already ended or retired has no leg to end: nothing to say.
                let _ = tables.end_leg(get);
            });
        }
        #[cfg(feature = "liveliness")]
        self.state.departed.lose_tokens(&mut self.state.faces, id);
    }

    /// Fan one iteration's event of face `face` into the application layer, against that face's
    /// tables in the face table. A face the face table no longer holds hears nothing.
    #[cfg(all(feature = "queryable", wz_round))]
    pub(super) fn dispatch_event(&mut self, face: HeldFace, event: IterationEvent<'_, '_>) {
        self.dispatch_event_to(face, event, Planes::All);
    }

    /// Fan one iteration's event of face `face` into the planes `planes` names, against that
    /// face's tables in the face table. A face the face table no longer holds hears nothing.
    pub(super) fn dispatch_event_to(
        &mut self,
        face: HeldFace,
        event: IterationEvent<'_, '_>,
        planes: Planes,
    ) {
        // A record is no event: every sink hands it by its kind (`Self::dispatch_record`).
        debug_assert!(
            !matches!(event, IterationEvent::InPlace(_)),
            "a lent record handed to the planes as an event"
        );
        #[cfg(feature = "group")]
        self.note_member(face, &event);
        #[cfg(feature = "declarations-synced-event")]
        let was_final = declarations_final(&self.state.faces, face);
        // A build that lends every record raises no other event a plane reads: its frames carry
        // no message (`OWNED_RECORDS`), and its records are handed by their kind.
        if wz_session_core::driver_loop::OWNED_RECORDS {
            self.fan_event(face, event, planes);
        }
        self.tell_watches_after(
            face,
            #[cfg(feature = "declarations-synced-event")]
            was_final,
        );
    }

    /// A member of the group whose face is `face` came or went, as `event` says: a peer row of the
    /// group's face in the face table, written as the member came, its arrival held untold for the
    /// session's watchers of its faces, and its departure held untold as it went, its row kept until
    /// that is told. A member is its row for every reader: the walk of the members, the changes of
    /// the faces told, their history.
    #[cfg(feature = "group")]
    fn note_member(&mut self, face: HeldFace, event: &IterationEvent<'_, '_>) {
        let at = face.at();
        let faces = &mut self.state.faces;
        match event {
            IterationEvent::MulticastPeerArrived(arrived) => {
                // A Join of a role the protocol does not define admits no member.
                let Some(whatami) = arrived.whatami else {
                    return;
                };
                let Ok(zid) =
                    wz_session_core::session_zid::SessionZid::new(arrived.peer.as_slice())
                else {
                    return;
                };
                let facts = wz_session_core::face_table::PeerFacts {
                    zid,
                    addr: arrived.locator,
                    whatami,
                };
                let Some(id) = faces.add_peer(at, facts) else {
                    return;
                };
                #[cfg(target_has_atomic = "ptr")]
                faces.peer_came(id, &self.state.watchers);
                #[cfg(not(target_has_atomic = "ptr"))]
                let _ = id;
            }
            IterationEvent::MulticastPeerLost(lost) => {
                let Some(id) = faces
                    .peers_of(at)
                    .find(|(_, facts)| facts.zid.as_slice() == lost.peer.as_slice())
                    .map(|(id, _)| id)
                else {
                    return;
                };
                #[cfg(target_has_atomic = "ptr")]
                faces.depart_peer(at, id, &self.state.watchers);
                #[cfg(not(target_has_atomic = "ptr"))]
                faces.drop_peer(at, id);
            }
            _ => {}
        }
    }

    /// The fan of [`Self::dispatch_event_to`] over the planes `planes` names, then what the
    /// face's legs take of the event, for a build whose tables read owned records.
    fn fan_event(&mut self, face: HeldFace, event: IterationEvent<'_, '_>, planes: Planes) {
        self.with_face(face, true, &mut |app, delivery, set, asks, others| {
            let others = others_of(others);
            match planes {
                // The session says nothing of a push no subscription took, so the count the
                // fan returns of them is not kept.
                #[cfg(wz_round)]
                Planes::All => {
                    app.dispatch_event_among(
                        delivery,
                        &mut set.peer,
                        asks,
                        event,
                        &others,
                        READ_TAKES,
                    );
                }
                // An event that reaches every plane here is no record (`Self::dispatch_record`)
                // and no copied frame (`Planes::BesideSubscribers`): the subscribers' side reads
                // nothing of it, and the read hands every sample out itself (`pinned`).
                #[cfg(not(wz_round))]
                Planes::All => app.dispatch_event_beside_subscribers(
                    delivery,
                    &mut set.peer,
                    asks,
                    event,
                    &others,
                    READ_TAKES,
                ),
                #[cfg(not(wz_round))]
                Planes::BesideSubscribers => app.dispatch_event_beside_subscribers(
                    delivery,
                    &mut set.peer,
                    asks,
                    event,
                    &others,
                    COPIED_TAKES,
                ),
            }
        });
        // The fan hands the legs nothing (`FaceAsks`): what they take of the event follows it, in
        // its order.
        #[cfg(feature = "query")]
        self.take_answers_of(face, event);
    }

    /// One record of face `face` lent where its frame lies, handed to the planes its kind names
    /// against that face's tables in the face table (`SlotObserverOf::dispatch_record_among`, or,
    /// where the read hands each sample out itself, `SlotObserverOf::dispatch_record_but_samples`),
    /// then to the face's legs and the gets' rows, in its order. A face the face table no longer
    /// holds hears nothing.
    pub(super) fn dispatch_record(
        &mut self,
        face: HeldFace,
        record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
    ) {
        #[cfg(all(test, feature = "std"))]
        if record.kind() == wz_session_core::driver_loop::RecordKind::Push {
            self.state.delivery.counts.pushes.2 += 1;
        }
        #[cfg(feature = "declarations-synced-event")]
        let was_final = declarations_final(&self.state.faces, face);
        self.with_face(face, true, &mut |app, delivery, set, asks, others| {
            let others = others_of(others);
            #[cfg(wz_round)]
            app.dispatch_record_among(delivery, &mut set.peer, asks, record, &others, READ_TAKES);
            #[cfg(not(wz_round))]
            app.dispatch_record_but_samples(
                delivery,
                &mut set.peer,
                asks,
                record,
                &others,
                READ_TAKES,
            );
        });
        #[cfg(feature = "query")]
        self.take_lent_answer(face, record);
        self.tell_watches_after(
            face,
            #[cfg(feature = "declarations-synced-event")]
            was_final,
        );
    }

    /// Hand `sample`, which the session itself published, to each of its subscribers that hears
    /// the session's own messages: how many.
    #[cfg(all(feature = "local-subscriber", wz_round))]
    pub(super) fn local_publish(
        &mut self,
        sample: &dyn wz_session_core::sink::SampleView,
    ) -> usize {
        wz_session_core::pubsub::LocalSubscribers::local_publish(
            &mut self.state.app.tables,
            &mut self.state.delivery,
            sample,
        )
    }

    /// Ask the session's own queryables `query`, a get of the session's own on `keyexpr`: each
    /// that matches begins a call and holds the get's Final (`QueryPlane::arrive`), so none
    /// stages a reply into `replies`. How many matched.
    #[cfg(feature = "local-queryable")]
    pub(super) fn ask_own_queryables<S: wz_session_core::bounded::Storage>(
        &mut self,
        envelope: wz_session_core::query::QueryEnvelope,
        keyexpr: &str,
        query: &wz_session_core::wire::parts::QueryOwned,
        replies: &mut wz_session_core::reply_stage::ReplyStage<S>,
    ) -> usize {
        let (_, queryables) = self.state.app.tables.queries_mut();
        wz_session_core::query::ask_local_queryables(
            queryables,
            &mut self.state.delivery,
            envelope,
            keyexpr,
            query,
            None,
            replies,
        )
    }

    /// Tell the declaration watches what the one `Declare` `message` of a copied frame of face
    /// `face` declares, as that face's peer `peer` reads (`DeclWatches::hear_link`), and that its
    /// peer ended its initial declarations if the message ends them: the frame's own dispatch
    /// leaves its Declares to this (`COPIED_TAKES`). A face the face table no longer holds tells
    /// nothing.
    #[cfg(all(
        any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ),
        not(wz_round)
    ))]
    pub(super) fn dispatch_declare_message(
        &mut self,
        face: HeldFace,
        message: &wz_session_core::network_message::NetworkMessage,
        peer: impl FnOnce() -> Option<wz_session_core::session_zid::SessionZid>,
    ) {
        #[cfg(feature = "declarations-synced-event")]
        let was_final = declarations_final(&self.state.faces, face);
        self.state.decl_watches.hear_link(peer);
        self.with_face(face, true, &mut |app, _, set, asks, others| {
            app.dispatch_declare_message(&mut set.peer, &*asks, message, &others_of(others));
        });
        #[cfg(feature = "declarations-synced-event")]
        if !was_final && declarations_final(&self.state.faces, face) {
            self.state.decl_watches.heard_synced();
        }
        self.state.decl_watches.heard_all();
    }

    /// Stage for the peer of face `face` what the application did to its subscriptions since the
    /// peer last looked, so the drain that follows sends it: the future push a subscription
    /// registered after the peer's interest is owed, and the retraction of an aggregate
    /// declaration the last matching subscription stood for. Only a build whose session core
    /// keeps its peers' Interests (`interest-future`) has any to reconcile.
    #[cfg(wz_interest_future)]
    fn reconcile_subscribers(&mut self, face: HeldFace) {
        // Handed out to be written, as `Self::with_face` hands a face's tables out.
        self.state.matching.wrote();
        if let Some(set) = self.state.faces.set_mut(face) {
            reconcile_face(&self.state.app, set);
        }
    }

    /// Drain what the last [`Self::dispatch_event_to`] of face `face` staged, EXCEPT the `Final`s
    /// the queries owe: the replies, the answers to the peer's interests and the terminated-get
    /// prunes leave through `actions`. The `Final`s are taken with
    /// [`take_pending_final_rids`].
    #[cfg(feature = "queryable")]
    pub(super) fn flush_pending_replies<S>(&mut self, face: HeldFace, actions: &S)
    where
        S: ResponseSink + DeclareReplySink + LivelinessGetPrune,
    {
        #[cfg(wz_interest_future)]
        self.reconcile_subscribers(face);
        self.with_face(face, true, &mut |app, _, set, _, _| {
            app.flush_pending_replies(&mut set.peer, &mut NoRequesters, actions);
        });
    }

    /// A Push of face `face` lent where its frame lies ([`super::lent_push`]), handed to the
    /// subscribers' plane alone, which is the one plane that reads a Push: the fan over every plane
    /// ([`Self::dispatch_event_to`]) is spared, and so are the watches' staging, which a Push
    /// stages nothing into. What follows the dispatch of a record is put off to the end of the run
    /// of Pushes it is one of ([`Self::settle`]). A face the face table no longer holds hears
    /// nothing. A session whose read steps its one link itself hands a lent Push out one subscriber
    /// at a time instead (`Self::lend_push`).
    #[cfg(wz_round)]
    pub(super) fn dispatch_push(&mut self, face: HeldFace, record: &InPlaceRecord<'_, '_>) {
        #[cfg(all(test, feature = "std"))]
        let looked = self.state.delivery.counts.face_lookups;
        self.with_face(face, false, &mut |app, delivery, set, _, _| {
            set.peer
                .subscribers
                .dispatch_record(&mut app.tables, delivery, record);
        });
        #[cfg(all(test, feature = "std"))]
        self.state.delivery.counts.counted_push(looked);
    }

    /// A Response or a ResponseFinal of face `face` lent where its frame lies
    /// ([`super::lent_reply`]), handed to the face's pending gets alone, the one plane that reads a
    /// reply, as a Push is handed to the subscribers' plane alone ([`Self::dispatch_push`]). The
    /// legs and the gets' rows it writes are the session's own asks, so it stages nothing for the
    /// face's peer and no drain follows it ([`Self::settle`]). A face the face table no longer
    /// holds hears nothing.
    #[cfg(feature = "query")]
    pub(super) fn dispatch_reply(&mut self, face: HeldFace, record: &InPlaceRecord<'_, '_>) {
        self.take_lent_answer(face, record);
        // A Response is counted where it is lent (`Self::lend_reply`).
        #[cfg(all(test, feature = "std"))]
        if record.response().is_none() {
            self.state.delivery.counts.replies_alone += 1;
        }
    }

    /// What a face's legs and the gets' rows take of `event`, a copied frame of face `face`,
    /// after the observer's fan, in the frame's order (`FaceAsks`): each
    /// ResponseFinal ends its leg at the last its face owes, and then that leg of its get's row,
    /// each DeclFinal a snapshot's alike; in a build that keeps a round, each Response and each
    /// alive token answering a pending snapshot is admitted to its get's row and offered to the
    /// round with the call admission began. The read that hands each record out as it reads it
    /// hands the Responses and tokens to their gets itself (`replies`, `pinned`), so in its build
    /// this takes the Finals alone. A face the face table no longer holds hears nothing.
    #[cfg(feature = "query")]
    fn take_answers_of(&mut self, face: HeldFace, event: IterationEvent<'_, '_>) {
        if let IterationEvent::Poll(
            wz_session_core::driver_loop::DriverLoopOutcome::FramePayload { messages, .. },
        ) = event
        {
            for message in wz_session_core::driver_loop::owned_records(messages).unwrap_or_default()
            {
                self.take_owned_answer(face, message);
            }
        }
    }

    /// [`Self::take_answers_of`] for one record lent where its frame lies, which
    /// [`Self::dispatch_record`] hands it after the planes.
    #[cfg(feature = "query")]
    fn take_lent_answer(&mut self, face: HeldFace, record: &InPlaceRecord<'_, '_>) {
        #[cfg(wz_round)]
        self.offer_lent_reply(face, record);
        if let Some(response_final) = record.response_final() {
            self.end_get_leg(face, response_final.request_id);
        }
        #[cfg(feature = "liveliness-get")]
        if let Some(declare) = record.declare() {
            if let Some(interest_id) =
                wz_session_core::declare::liveliness_get::snapshot_final_view(declare)
            {
                self.end_snapshot_leg(face, interest_id);
            }
            #[cfg(wz_round)]
            {
                let mut room = wz_session_core::wireexpr_resolve::KeyexprRow::new_static();
                if let Some(interest_id) = self.claim_lent_token(face, record, &mut room) {
                    let key = wz_session_core::wireexpr_resolve::KeyexprOut::as_str(&room);
                    self.offer_token(face, interest_id, key);
                }
            }
        }
    }

    /// [`Self::take_answers_of`] for one record of a frame the copying receive decoded.
    #[cfg(feature = "query")]
    fn take_owned_answer(
        &mut self,
        face: HeldFace,
        message: &wz_session_core::network_message::NetworkMessage,
    ) {
        use wz_session_core::network_message::NetworkMessage;
        match message {
            #[cfg(wz_round)]
            NetworkMessage::Response(response) => {
                if let Some(reply) = self.take_reply(face, response) {
                    let call = self.admit_reply(face, &reply);
                    self.state.delivery.offer_reply(call, &reply);
                }
            }
            NetworkMessage::ResponseFinal(response_final) => {
                self.end_get_leg(face, response_final.request_id);
            }
            #[cfg(feature = "liveliness-get")]
            NetworkMessage::Declare(declare) => {
                if let Some(interest_id) =
                    wz_session_core::declare::liveliness_get::snapshot_final(declare)
                {
                    self.end_snapshot_leg(face, interest_id);
                }
                #[cfg(wz_round)]
                {
                    let mut room = wz_session_core::wireexpr_resolve::KeyexprRow::new_static();
                    if let Some(interest_id) = self.claim_token(face, declare, &mut room) {
                        let key = wz_session_core::wireexpr_resolve::KeyexprOut::as_str(&room);
                        self.offer_token(face, interest_id, key);
                    }
                }
            }
            _ => {}
        }
    }

    /// A Final of the leg `rid` names on face `face` came: the leg ends at the last its face
    /// owes, and then that leg of its get's row, the last leg ending the get answered, which the
    /// delivery after the hold hands out.
    #[cfg(feature = "query")]
    fn end_get_leg(&mut self, face: HeldFace, rid: wz_session_core::wire_id::RequestId) {
        let Some(set) = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        ) else {
            return;
        };
        if let Some(get) = self.state.gets.queries.end_leg(&mut set.legs.queries, rid) {
            // A get already ended or retired has no leg left to end: nothing to say.
            let _ = self.state.app.tables.end_leg(get);
        }
    }

    /// The DeclFinal of the snapshot `interest_id` names on face `face` came: its leg there ends,
    /// as a query's leg ends at its Final ([`Self::end_get_leg`]).
    #[cfg(feature = "liveliness-get")]
    fn end_snapshot_leg(&mut self, face: HeldFace, interest_id: u64) {
        let Some(set) = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        ) else {
            return;
        };
        let leg = snapshot_leg(interest_id);
        if let Some(get) = self
            .state
            .gets
            .snapshots
            .end_leg(&mut set.legs.snapshots, leg)
        {
            // A snapshot already ended or retired has no leg left to end: nothing to say.
            let _ = self.state.app.tables.end_leg(get);
        }
    }

    /// The reply of the Response `record` of face `face` lends, read as the read that hands each
    /// record out reads it (`Self::lend_reply`, or its owned projection), admitted to the get its
    /// leg names and offered to the round with the call admission began. A record that is no
    /// Response offers nothing.
    #[cfg(all(feature = "query", wz_round))]
    fn offer_lent_reply(&mut self, face: HeldFace, record: &InPlaceRecord<'_, '_>) {
        let mut room = wz_session_core::reply::ReplyRoom::default();
        let read = self.lend_reply(face, record, &mut room);
        match read {
            Ok(Some(reply)) => {
                // SAFETY: what the reply borrows (the frame, `room`, the face's peer) is neither
                // written nor let go of while it is admitted and offered: the admission writes the
                // tables' row of the get and the face's legs alone.
                let reply = unsafe { super::reply_past_the_read(reply, record) };
                let call = self.admit_reply(face, &reply);
                self.state.delivery.offer_reply(call, &reply);
            }
            Ok(None) => {}
            Err(wz_session_core::driver_loop::OwedToProjection) => {
                if let Some(reply) = self.project_reply(face, record) {
                    let call = self.admit_reply(face, &reply);
                    self.state.delivery.offer_reply(call, &reply);
                }
            }
        }
    }

    /// The alive token at `keyexpr` answering the snapshot `interest_id` names on face `face`,
    /// admitted to the snapshot's row and offered to the round with the call admission began.
    #[cfg(all(feature = "liveliness-get", wz_round))]
    fn offer_token(&mut self, face: HeldFace, interest_id: u64, keyexpr: &str) {
        let reply = wz_session_core::declare::liveliness_get::token_reply(interest_id, keyexpr);
        let call = self.admit_token(face, interest_id, &reply);
        self.state.delivery.offer_reply(call, &reply);
    }

    /// A Push of face `face` lent where its frame lies, read into the sample its subscribers are
    /// handed, over the frame, the face's peer and `room` (`SubscriberPeer::lend_in_place`), for
    /// a walk that hands it to one subscriber at a time with the session let go of (`pinned`).
    /// A face the face table no longer holds lends nothing.
    #[cfg(not(wz_round))]
    pub(super) fn lend_push<'s, 'a: 's>(
        &'s mut self,
        face: HeldFace,
        record: &InPlaceRecord<'a, '_>,
        room: &'s mut PeerRoom,
    ) -> LentPush<'s> {
        match face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        ) {
            Some(set) => set
                .peer
                .subscribers
                .lend_in_place(&self.state.app.tables, record, room),
            None => Ok(None),
        }
    }

    /// The query of the Request of face `face` that `record` lends, read over the frame, the face's
    /// peer and `room` under one lookup of the face, for a read that hands it to each queryable it
    /// reaches with the session let go of (`queries`). `None` for a Request no queryable is handed,
    /// what it owes staged in the face's Finals, and for a face the face table no longer holds;
    /// `OwedToProjection` for one the lent form does not represent.
    #[cfg(all(not(wz_round), feature = "queryable"))]
    pub(super) fn pin_request<'s, 'r: 's, 'f: 'r>(
        &'s mut self,
        face: HeldFace,
        record: &InPlaceRecord<'r, 'f>,
        room: &'s mut wz_session_core::wireexpr_resolve::KeyexprBuf,
    ) -> Result<
        Option<wz_session_core::query::pinned::PinnedQuery<'s>>,
        wz_session_core::driver_loop::OwedToProjection,
    > {
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        );
        let app = &*self.state.app;
        let Some(face) = looked else {
            return Ok(None);
        };
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&app.tables);
        let spaces = face.peer.subscribers.mapping_spaces_over(own);
        face.peer
            .queries
            .pin_request_in_place(record, spaces, room, &mut face.peer.finals)
    }

    /// The peer token of the Declare of face `face` that `record` lends, read over the frame and
    /// the face's peer under one lookup of the face, which counts as a write of the face's tables,
    /// whose token it may bind: an alive token answering a pending liveliness get is that get's,
    /// its key written into `key` (`TokenLent::Token`), and any other token bound or unbound is
    /// news for the liveliness subscribers, written into `news` (`TokenLent::News`). Nothing for a
    /// declaration of another kind, a token whose interest a pending get names, and a face the
    /// face table no longer holds.
    #[cfg(all(not(wz_round), feature = "liveliness"))]
    pub(super) fn lend_token(
        &mut self,
        face: HeldFace,
        record: &InPlaceRecord<'_, '_>,
        #[cfg(feature = "liveliness-get")] key: &mut wz_session_core::wireexpr_resolve::KeyexprRow,
        news: &mut wz_session_core::declare::liveliness_subscriber::TokenNews,
    ) -> TokenLent {
        let looked = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            true,
        );
        let app = &*self.state.app;
        let Some(face) = looked else {
            return TokenLent::Nothing;
        };
        let Some(declare) = record.declare() else {
            return TokenLent::Nothing;
        };
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&app.tables);
        let spaces = face
            .peer
            .subscribers
            .mapping_spaces_over(own)
            .from_sender(record.sender());
        // An alive token answering a pending liveliness get is that get's alone; a token whose
        // interest a pending get names is left to the get's legs.
        #[cfg(feature = "liveliness-get")]
        {
            let snapshots = &self.state.gets.snapshots;
            // The face's snapshots are the session's legs chained from its row.
            let asked = face.legs.snapshots;
            let pending = |id| snapshots.get_of(&asked, snapshot_leg(id)).is_some();
            // The engine reads no count of keys past the room; the claim needs one to write to.
            let mut oversize = 0;
            let claimed = wz_session_core::declare::liveliness_get::claim_answering_token_view(
                declare,
                pending,
                spaces,
                key,
                &mut oversize,
            );
            if let Some(interest_id) = claimed {
                return TokenLent::Token(interest_id);
            }
            if declare.interest_id.is_some_and(pending) {
                return TokenLent::Nothing;
            }
        }
        let told = face.peer.tokens.take_token_view(
            &declare.body,
            spaces,
            declare.interest_id.is_some(),
            news,
        );
        if told {
            TokenLent::News
        } else {
            TokenLent::Nothing
        }
    }

    /// The subscribers' side of `message`, one owned record of a frame of face `face`, taken ahead
    /// of the frame's other planes (`Planes::BesideSubscribers`): a Push's projection, which the
    /// caller hands out one subscriber at a time, and any other record taken as the frame's
    /// dispatch takes it (`SubscriberPeer::take_record`). A face the face table no longer holds
    /// takes nothing.
    #[cfg(not(wz_round))]
    pub(super) fn take_subscriber_record(
        &mut self,
        face: HeldFace,
        message: &wz_session_core::network_message::NetworkMessage,
        reliability: wz_session_core::sample::Reliability,
    ) -> Option<wz_session_core::sample::Sample> {
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            true,
        )?;
        set.peer
            .subscribers
            .take_record(&mut self.state.app.tables, message, reliability)
    }

    /// The owned projection of the Push of face `face` that `record` lends, which the lent form
    /// does not represent (`OwedToProjection`): the sample the copying receive delivers for it.
    /// A face the face table no longer holds projects nothing.
    #[cfg(not(wz_round))]
    pub(super) fn project_push(
        &mut self,
        face: HeldFace,
        record: &InPlaceRecord<'_, '_>,
    ) -> Option<wz_session_core::sample::Sample> {
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        )?;
        set.peer
            .subscribers
            .project_in_place(&self.state.app.tables, record)
    }

    /// The reply of the Response of face `face` that `record` lends, read over the frame, the
    /// face's peer and `room` as the face's dispatch reads it
    /// (`wz_session_core::reply::lend_response`), for a read that hands it to the get it
    /// answers with the session let go of (`replies`). A record that is no Response, and a face
    /// the face table no longer holds, lend nothing.
    #[cfg(feature = "query")]
    pub(super) fn lend_reply<'s, 'a: 's, 'f>(
        &'s mut self,
        face: HeldFace,
        record: &InPlaceRecord<'a, 'f>,
        room: &'s mut wz_session_core::reply::ReplyRoom,
    ) -> wz_session_core::reply::LentResponse<'s, 'f> {
        let Some(response) = record.response_read() else {
            return Ok(None);
        };
        // Handed to the gets alone, as a ResponseFinal is (`Self::dispatch_reply`).
        #[cfg(all(test, feature = "std"))]
        {
            self.state.delivery.counts.replies_alone += 1;
        }
        match face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        ) {
            Some(set) => {
                let own =
                    wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
                let spaces = set
                    .peer
                    .subscribers
                    .mapping_spaces_over(own)
                    .from_sender(record.sender());
                wz_session_core::reply::lend_response(response, spaces, room)
            }
            None => Ok(None),
        }
    }

    /// The owned projection of the Response of face `face` that `record` lends, which the lent
    /// form does not represent (`OwedToProjection`): the reply the copying receive delivers
    /// for it. A face the face table no longer holds projects nothing.
    #[cfg(feature = "query")]
    pub(super) fn project_reply(
        &mut self,
        face: HeldFace,
        record: &InPlaceRecord<'_, '_>,
    ) -> Option<wz_session_core::reply::InboundReply> {
        let response = record.response()?;
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        )?;
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
        let spaces = set
            .peer
            .subscribers
            .mapping_spaces_over(own)
            .from_sender(record.sender());
        set.replies.project_response(response, spaces)
    }

    /// The reply `response`, a record of a frame of face `face` the copying receive decoded, is
    /// delivered as (`ReplyReceive::take_response`), for a read that hands it to the get it
    /// answers with the session let go of (`replies`), the frame's other planes told the rest of
    /// it after (`Planes::BesideSubscribers`). A face the face table no longer holds takes nothing.
    #[cfg(feature = "query")]
    pub(super) fn take_reply(
        &mut self,
        face: HeldFace,
        response: &wz_session_core::wire::ResponseOwned,
    ) -> Option<wz_session_core::reply::InboundReply> {
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        )?;
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
        let spaces = set.peer.subscribers.mapping_spaces_over(own);
        set.replies.take_response(response, spaces)
    }

    /// Admit `reply`, lent (`Self::lend_reply`) or projected by [`Self::project_reply`], to the
    /// get its id names (the face's key gate, then the get's row the id carries, compared whole by
    /// the admission), under the get's standing, gate
    /// and consolidation (`SessionTables::admit_reply`): the call begun on the get's row for a
    /// reply let through, to make once the session is let go of. A reply held back, dropped, or of
    /// a face the face table no longer holds begins none.
    #[cfg(feature = "query")]
    pub(super) fn admit_reply(
        &mut self,
        face: HeldFace,
        reply: &dyn wz_session_core::reply_sink::ReplyView,
    ) -> Option<GetCall> {
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        )?;
        // The face's key gate, then the get the id names in the tables: every leg to a peer
        // carries its get's one id, so no leg is read for a reply.
        if !set.replies.admits_key(reply) {
            return None;
        }
        // The handle is read off the id, the row looked at by the admission alone.
        let get = wz_session_core::session_tables::get_of_request(reply.rid())?;
        admit_to(&mut self.state.app.tables, get, GetKind::Query, reply)
    }

    /// Admit `reply`, made by one of the session's own queryables, to the get its leg on the
    /// session's own queryables names, as [`Self::admit_reply`] admits a peer's.
    #[cfg(feature = "local-queryable")]
    pub(super) fn admit_local_reply(
        &mut self,
        reply: &dyn wz_session_core::reply_sink::ReplyView,
    ) -> Option<GetCall> {
        if !self.state.gets.own.replies.admits_key(reply) {
            return None;
        }
        let get = self.state.gets.own_get_of(reply.rid())?;
        admit_to(&mut self.state.app.tables, get, GetKind::Query, reply)
    }

    /// The session's own queryables owe the leg `rid` names no more: it ends, and with it that leg
    /// of its get's row, the last ending the get answered.
    #[cfg(feature = "local-queryable")]
    pub(super) fn end_local_leg(&mut self, rid: wz_session_core::wire_id::RequestId) {
        if let Some(get) = self.state.gets.end_own_leg(rid) {
            // A get already ended or retired has no leg left to end: nothing to say.
            let _ = self.state.app.tables.end_leg(get);
        }
    }

    /// The alive token `declare`, a record of a frame of face `face` the copying receive decoded,
    /// answers a pending liveliness get with: its key written into `room` and the interest id it
    /// answers (`LivelinessGetDispatch::claim_token`), for a read that hands it to the get with
    /// the session let go of (`replies`). A declaration that answers no pending get, and a face
    /// the face table no longer holds, claim nothing.
    #[cfg(feature = "liveliness-get")]
    pub(super) fn claim_token(
        &mut self,
        face: HeldFace,
        declare: &wz_session_core::transport_profile::owned::DeclareOwned,
        room: &mut dyn wz_session_core::wireexpr_resolve::KeyexprOut,
    ) -> Option<u64> {
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        )?;
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
        let chain = set.legs.snapshots;
        let spaces = set.peer.subscribers.mapping_spaces_over(own);
        let snapshots = &self.state.gets.snapshots;
        // The engine reads no count of keys past the room; the claim needs one to write to.
        let mut oversize = 0;
        wz_session_core::declare::liveliness_get::claim_answering_token(
            declare,
            |id| snapshots.get_of(&chain, snapshot_leg(id)).is_some(),
            spaces,
            room,
            &mut oversize,
        )
    }

    /// [`Self::claim_token`] for the Declare `record` lends where its frame lies. A record that is
    /// no Declare claims nothing.
    #[cfg(all(feature = "liveliness-get", wz_round))]
    fn claim_lent_token(
        &mut self,
        face: HeldFace,
        record: &InPlaceRecord<'_, '_>,
        room: &mut dyn wz_session_core::wireexpr_resolve::KeyexprOut,
    ) -> Option<u64> {
        let declare = record.declare()?;
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        )?;
        let chain = set.legs.snapshots;
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
        let spaces = set
            .peer
            .subscribers
            .mapping_spaces_over(own)
            .from_sender(record.sender());
        let snapshots = &self.state.gets.snapshots;
        // The engine reads no count of keys past the room; the claim needs one to write to.
        let mut oversize = 0;
        wz_session_core::declare::liveliness_get::claim_answering_token_view(
            declare,
            |id| snapshots.get_of(&chain, snapshot_leg(id)).is_some(),
            spaces,
            room,
            &mut oversize,
        )
    }

    /// The query of `request`, a Request of face `face` the copying receive decoded or the owned
    /// projection of one the lent form does not represent, read for a walk that hands it to each
    /// queryable it reaches with the session let go of (`queries`), what the Request does not
    /// hold kept in `room` (`QueryPeer::pin_request`): it borrows the face's peer, as long as
    /// the session is held. `None`, with what the Request owes staged in the face's Finals, for
    /// one no queryable is handed, and for a face the face table no longer holds.
    #[cfg(all(feature = "queryable", not(wz_round)))]
    pub(super) fn pin_owned_query<'q>(
        &'q mut self,
        face: HeldFace,
        request: &'q wz_session_core::wire::RequestOwned,
        room: &'q mut wz_session_core::query::pinned::QueryRoom,
    ) -> Option<wz_session_core::query::pinned::PinnedQuery<'q>> {
        let set = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        )?;
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
        let spaces = set.peer.subscribers.mapping_spaces_over(own);
        set.peer
            .queries
            .pin_request(request, spaces, room, &mut set.peer.finals)
    }

    /// Admit `reply`, the alive token claimed for the snapshot `interest_id` names on face `face`
    /// (`Self::claim_token`), to that snapshot's row, as [`Self::admit_reply`] admits a peer's
    /// reply: the call begun for it, to make once the session is let go of, or to offer the round.
    /// A face the face table no longer holds, and a snapshot no leg of it names, begin none.
    #[cfg(feature = "liveliness-get")]
    pub(super) fn admit_token(
        &mut self,
        face: HeldFace,
        interest_id: u64,
        reply: &dyn wz_session_core::reply_sink::ReplyView,
    ) -> Option<GetCall> {
        let chain = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            false,
        )?
        .legs
        .snapshots;
        let get = self
            .state
            .gets
            .snapshots
            .get_of(&chain, snapshot_leg(interest_id))?;
        admit_to(&mut self.state.app.tables, get, GetKind::Snapshot, reply)
    }

    /// What face `face`'s peer is owed outside the dispatch of a record that drains it, under one
    /// lookup of the face: the subscribers' tables reconciled with what the application registered
    /// since, what anything staged drained through `actions` ([`Self::flush_pending_replies`]).
    /// Settled once after a run of lent Pushes (`Self::dispatch_push`, or `Self::lend_push`), and
    /// after the application declares or undeclares a subscriber, which no record of the peer's
    /// need follow. A face the face table no longer holds owes nothing.
    #[cfg(all(feature = "queryable", any(wz_round, wz_interest_answer)))]
    pub(super) fn settle<S>(&mut self, face: HeldFace, actions: &S)
    where
        S: ResponseSink + DeclareReplySink + LivelinessGetPrune,
    {
        let SessionState {
            faces,
            app,
            delivery,
            matching,
            ..
        } = &mut *self.state;
        if let Some(set) = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut delivery.counts,
            matching,
            faces,
            face,
            false,
        ) {
            settle_set(app, delivery, set, actions);
        }
    }

    /// Fan and drain in one call, the `Final`s with the rest: what a session with no queryable
    /// to wait for does with each event.
    #[cfg(all(not(feature = "queryable"), wz_round))]
    pub(super) fn dispatch<S>(&mut self, face: HeldFace, event: IterationEvent<'_, '_>, actions: &S)
    where
        S: ResponseSink + DeclareReplySink + LivelinessGetPrune,
    {
        self.dispatch_to(face, event, Planes::All, actions);
    }

    /// Fan and drain one event of face `face` into the planes `planes` names, the `Final`s with
    /// the rest.
    #[cfg(not(feature = "queryable"))]
    pub(super) fn dispatch_to<S>(
        &mut self,
        face: HeldFace,
        event: IterationEvent<'_, '_>,
        planes: Planes,
        actions: &S,
    ) where
        S: ResponseSink + DeclareReplySink + LivelinessGetPrune,
    {
        self.dispatch_event_to(face, event, planes);
        self.drain_after(face, actions);
    }

    /// What the dispatch of face `face`'s last record or event staged, the `Final`s with the rest,
    /// drained through `actions`: what a session with no queryable to wait for does after each
    /// record it hands by its kind (`Self::dispatch_record`), as `Self::dispatch_to` does after
    /// an event.
    #[cfg(not(feature = "queryable"))]
    pub(super) fn drain_after<S>(&mut self, face: HeldFace, actions: &S)
    where
        S: ResponseSink + DeclareReplySink + LivelinessGetPrune,
    {
        #[cfg(wz_interest_future)]
        self.reconcile_subscribers(face);
        self.with_face(face, true, &mut |app, _, set, _, _| {
            app.flush_pending(&mut set.peer, &mut NoRequesters, actions);
        });
    }

    /// What face `face`'s peer is owed outside the dispatch of a record, drained under one lookup
    /// of the face, as `dispatch_to` drains after every other record: after a run of lent Pushes
    /// (`Self::dispatch_push`, or `Self::lend_push`), and after the application declares or
    /// undeclares a subscriber.
    #[cfg(all(not(feature = "queryable"), any(wz_round, wz_interest_answer)))]
    pub(super) fn settle<S>(&mut self, face: HeldFace, actions: &S)
    where
        S: ResponseSink + DeclareReplySink + LivelinessGetPrune,
    {
        let SessionState {
            faces,
            app,
            delivery,
            matching,
            ..
        } = &mut *self.state;
        if let Some(set) = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut delivery.counts,
            matching,
            faces,
            face,
            false,
        ) {
            settle_set(app, delivery, set, actions);
        }
    }

    /// The link of face `id` was lost: every subscriber and queryable its peer declared is gone,
    /// and the matching listeners are told what that makes of them, the other faces' peers
    /// counting as they do.
    pub(super) fn flush_declarations_on_link_loss(&mut self, id: FaceId) -> usize {
        let face = self.state.faces.held(id);
        let mut flushed = 0;
        self.with_face(face, true, &mut |app, _, set, _, others| {
            flushed = app.flush_declarations_on_link_loss_among(&mut set.peer, &others_of(others));
        });
        flushed
    }

    /// Retract the tokens of every face whose link was lost, a token at a time while `room` says
    /// its `Delete` can be taken now: those of the faces the face table holds first, then those of
    /// the faces that went, in the order they went, each face's in ascending id. Whether none is
    /// owed any more. The tokens left wait where they are, in order.
    #[cfg(all(feature = "liveliness", wz_round))]
    pub(super) fn retract_owed(&mut self, room: &mut dyn FnMut() -> bool) -> bool {
        self.state.matching.wrote();
        let SessionState {
            faces,
            app,
            #[cfg(any(feature = "listen", feature = "group"))]
            departed,
            delivery,
            ..
        } = &mut *self.state;
        let app: &mut App = app;
        #[cfg(any(feature = "listen", feature = "group"))]
        let owed = &mut departed.owed;
        let mut done = true;
        faces.each_mut(&mut |_, set| {
            if set.retracting {
                set.retracting = !app.flush_liveliness_on_link_loss_while(
                    &mut *delivery,
                    &mut set.peer,
                    &mut *room,
                );
                if set.retracting {
                    done = false;
                    return false;
                }
            }
            true
        });
        if !done {
            return false;
        }
        // The faces that went, in the order they went.
        #[cfg(any(feature = "listen", feature = "group"))]
        if !owed.retract_while(app, delivery, room) {
            return false;
        }
        true
    }

    /// The peer token `declare`, a record of a frame of face `face` the copying receive decoded,
    /// bound or unbound as [`Self::lend_token`] binds a lent one's, its news written into `news`.
    #[cfg(all(feature = "liveliness", not(wz_round)))]
    pub(super) fn take_owned_token(
        &mut self,
        face: HeldFace,
        declare: &wz_session_core::transport_profile::owned::DeclareOwned,
        news: &mut wz_session_core::declare::liveliness_subscriber::TokenNews,
    ) -> bool {
        let Some(set) = face_set(
            #[cfg(all(test, feature = "std"))]
            &mut self.state.delivery.counts,
            &self.state.matching,
            &mut self.state.faces,
            face,
            true,
        ) else {
            return false;
        };
        #[cfg(feature = "liveliness-get")]
        if declare.interest_id.is_some_and(|id| {
            self.state
                .gets
                .snapshots
                .get_of(&set.legs.snapshots, snapshot_leg(id))
                .is_some()
        }) {
            return false;
        }
        let own = wz_session_core::pubsub::LocalSubscribers::own_space(&self.state.app.tables);
        let spaces = set.peer.subscribers.mapping_spaces_over(own);
        set.peer
            .tokens
            .take_token(&declare.body, spaces, declare.interest_id.is_some(), news)
    }
}

/// [`Dispatch::settle`] for `set`, a face's set its caller holds in the face's record, the
/// application's half `app` and the delivery `delivery` beside it, which counts the settle for
/// the tests.
#[cfg(all(feature = "queryable", any(wz_round, wz_interest_answer)))]
pub(super) fn settle_set<S>(
    app: &mut App,
    delivery: &mut RoundDelivery,
    set: &mut FaceRow,
    actions: &S,
) where
    S: ResponseSink + DeclareReplySink + LivelinessGetPrune,
{
    #[cfg(all(test, feature = "std", feature = "query"))]
    {
        delivery.counts.settles += 1;
    }
    #[cfg(not(all(test, feature = "std", feature = "query")))]
    let _ = delivery;
    #[cfg(wz_interest_future)]
    reconcile_face(app, set);
    app.flush_pending_replies(&mut set.peer, &mut NoRequesters, actions);
    // No `Final` is owed here: only a Request's dispatch owes one
    // (`wz_session_core::query::QueryPeer::dispatch_request_in_place` and
    // `QueryPeer::dispatch_messages_with`), and the dispatch of a record that is not a Push
    // takes every one it owed before the next record is read (`FaceDispatch::event`).
    debug_assert!(set.peer.finals.is_empty(), "a run of Pushes owes no Final");
}

/// [`Dispatch::settle`] for `set`, a face's set its caller holds in the face's record, the
/// application's half `app` and the delivery `delivery` beside it, which counts the settle for
/// the tests.
#[cfg(all(not(feature = "queryable"), any(wz_round, wz_interest_answer)))]
pub(super) fn settle_set<S>(
    app: &mut App,
    delivery: &mut RoundDelivery,
    set: &mut FaceRow,
    actions: &S,
) where
    S: ResponseSink + DeclareReplySink + LivelinessGetPrune,
{
    #[cfg(all(test, feature = "std", feature = "query"))]
    {
        delivery.counts.settles += 1;
    }
    #[cfg(not(all(test, feature = "std", feature = "query")))]
    let _ = delivery;
    #[cfg(wz_interest_future)]
    reconcile_face(app, set);
    app.flush_pending(&mut set.peer, &mut NoRequesters, actions);
}

/// The token liveliness subscriber `id` is owed next by its history, from where `cursor` stands:
/// the faces `faces` holds in ascending id, and on each the token of the lowest id above the last
/// one handed that its peer holds and the subscriber's pattern matches, as `app`'s tables hold the
/// subscriber. With it, the cursor to ask for the one after; `None` once every face is read. A face
/// that came up since is read in its turn, and one that went down is passed over.
#[cfg(feature = "liveliness")]
pub(super) fn next_history_token<'a>(
    app: &'a App,
    faces: &'a dyn FaceSets,
    id: u64,
    cursor: HistoryCursor,
) -> Option<(HistoryCursor, u64, &'a str)> {
    let mut face = match cursor.face {
        Some(face) => face,
        None => next_face_id(faces, None)?,
    };
    let mut after = cursor.after;
    loop {
        if let Some(set) = faces.set(faces.held(face)) {
            if let Some((token, key)) =
                set.peer
                    .tokens
                    .next_known_token(app.tables.liveliness_subscribers(), id, after)
            {
                let next = HistoryCursor {
                    face: Some(face),
                    after: Some(token),
                };
                return Some((next, token, key));
            }
        }
        face = next_face_id(faces, Some(face))?;
        after = None;
    }
}

/// The lowest id of a face `faces` holds above `above`, or of all of them for none.
#[cfg(feature = "liveliness")]
fn next_face_id(faces: &dyn FaceSets, above: Option<FaceId>) -> Option<FaceId> {
    let mut next: Option<FaceId> = None;
    faces.each(&mut |id, _| {
        if above.is_none_or(|above| id > above) && next.is_none_or(|next| id < next) {
            next = Some(id);
        }
    });
    next
}

/// Stage for `face`'s peer what the application did to its subscriptions since the peer last looked
/// ([`Dispatch::reconcile_subscribers`]): one body for every caller, not one for each that inlines
/// it. Only a build whose session core keeps its peers' Interests (`interest-future`) has any to
/// reconcile.
#[cfg(wz_interest_future)]
#[inline(never)]
fn reconcile_face(app: &App, face: &mut FaceRow) {
    face.peer.subscribers.reconcile(&app.tables);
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
unsafe fn let_go(app: &mut ManuallyDrop<App>) {
    // SAFETY: the caller's contract.
    unsafe { ManuallyDrop::drop(app) };
}

/// A face table of the registry's tests, as the engine's is to the registry: each face's set built
/// where its place lies by the registry under test, and released with the face.
#[cfg(all(test, any(wz_lent, wz_on_use)))]
pub(super) mod test_faces {
    use super::*;
    use wz_session_core::face_table::FaceKind;

    /// The times the life of a test's face is counted in: nothing steps it.
    const TIMES: LinkTimes = LinkTimes {
        open_timeout_ms: 1_000,
        redial_ms: None,
        dial_look_ms: 10,
        accept_timeout_ms: 1_000,
    };

    /// The declaration watches a test's session holds beside its registry, their events held in
    /// `delivery`'s round (`state_of`).
    #[cfg(all(
        any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ),
        wz_round,
        any(
            wz_lent,
            all(
                feature = "std",
                feature = "liveliness",
                any(feature = "listen", feature = "group")
            )
        )
    ))]
    fn watches_beside(delivery: &RoundDelivery) -> crate::engine::DeclWatchesOf {
        crate::engine::decl_watch::DeclWatches::under(&SessionLimits::defaults(), &delivery.round)
            .expect("the defaults admit the build's watches")
    }

    /// The declaration watches a test's session holds beside its registry.
    #[cfg(all(
        any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ),
        not(wz_round),
        any(
            wz_lent,
            all(
                feature = "std",
                feature = "liveliness",
                any(feature = "listen", feature = "group")
            )
        )
    ))]
    fn watches_beside(_: &RoundDelivery) -> crate::engine::DeclWatchesOf {
        crate::engine::decl_watch::DeclWatches::under(&SessionLimits::defaults())
            .expect("the defaults admit the build's watches")
    }

    /// No declaration watch: the build watches none.
    #[cfg(all(
        not(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        )),
        any(
            wz_lent,
            all(
                feature = "std",
                feature = "liveliness",
                any(feature = "listen", feature = "group")
            )
        )
    ))]
    fn watches_beside(_: &RoundDelivery) -> crate::engine::DeclWatchesOf {
        crate::engine::NoDeclWatches
    }

    /// A session's state of `app`, what the faces that went owe `departed`, the table of its faces
    /// `faces`, the key store `keys` and the legs of its gets `gets`, as the engine's
    /// state is made: its round and its queryables' plane, and a delivery of the two before them,
    /// the declaration watches of the build, and a plane of watchers of the faces with none, each
    /// the state's own and placed in memory the test leaks. What a test hands a dispatch.
    #[cfg(any(
        wz_lent,
        all(
            feature = "std",
            feature = "liveliness",
            any(feature = "listen", feature = "group")
        )
    ))]
    pub(in crate::engine) fn state_of(
        app: super::super::AppStore,
        departed: Departed,
        faces: FaceTable,
        keys: super::super::KeyStore,
        gets: super::super::GetsStore,
    ) -> super::super::SessionState {
        // SAFETY: the leaked owner is never dropped, so the state's is the round's one owner.
        #[cfg(wz_round)]
        let lane = unsafe { core::ptr::read(crate::round::leaked_placed(4)) };
        #[cfg(feature = "queryable")]
        let plane = {
            let at = core::ptr::NonNull::from(alloc::boxed::Box::leak(
                super::super::query::leaked_plane(1),
            ));
            // SAFETY: the plane lies whole in a box that is leaked, unmoved, and this owner is its
            // one owner.
            unsafe { wz_session_core::placed::Placed::written_at(at, |_| {}) }
        };
        let delivery = RoundDelivery {
            // SAFETY: the state holds the delivery in a field before the round's, so it goes first.
            #[cfg(wz_round)]
            round: unsafe { lane.share() },
            // SAFETY: as the round's, the plane's field being after the delivery's too.
            #[cfg(feature = "queryable")]
            plane: unsafe { plane.share() },
            counts: DispatchCounts::default(),
        };
        #[cfg(feature = "connectivity")]
        let watchers = {
            let mut place = alloc::boxed::Box::<super::super::FacePlane>::new_uninit();
            // SAFETY: the box's place is valid for writes of a plane, which stays there.
            unsafe {
                super::super::FacePlane::init_at(core::ptr::NonNull::from(&mut *place).cast())
            };
            let at = core::ptr::NonNull::from(alloc::boxed::Box::leak(place))
                .cast::<super::super::FacePlane>();
            // SAFETY: `init_at` wrote a whole plane, in a box that is leaked, unmoved, and this
            // owner is its one owner.
            unsafe { wz_session_core::placed::Placed::written_at(at, |_| {}) }
        };
        SessionState {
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
            #[cfg(feature = "shared-key-ids")]
            key_ids: None,
            #[cfg(not(feature = "shared-key-ids"))]
            key_ids: (),
            #[cfg(feature = "local-queryable")]
            local_requests: wz_session_core::session_state::LocalRequests::default(),
            #[cfg(not(feature = "local-queryable"))]
            local_requests: (),
            matching: wz_session_core::session_state::MatchingRead::default(),
            replay_pacing: None,
            #[cfg(feature = "queryable")]
            plane,
            #[cfg(not(feature = "queryable"))]
            plane: (),
            gets,
            #[cfg(wz_round)]
            lane,
            #[cfg(not(wz_round))]
            lane: (),
        }
    }

    /// The table of the faces of `sets`'s places, made by `sets`, over memory the test leaks or
    /// taken on use.
    pub(in crate::engine) fn faces_of(sets: Sets) -> FaceTable {
        let places = sets.face_places();
        #[cfg(wz_lent)]
        let store = {
            let leaked: &'static mut [MaybeUninit<FacePlace>] =
                Vec::leak((0..places).map(|_| MaybeUninit::uninit()).collect());
            // SAFETY: the places are a leaked array of places, aligned for one each and a place's
            // size apart, reached by the table alone and never given back.
            unsafe {
                wz_session_core::face_table::Strided::over(
                    core::ptr::NonNull::from(leaked).cast::<u8>(),
                    core::mem::size_of::<FacePlace>(),
                    places,
                )
            }
        };
        #[cfg(wz_on_use)]
        let store = wz_session_core::face_table::Allocated::counted(places)
            .expect("the host has the memory");
        FaceTable::made_by(store, sets)
    }

    /// Face `id` at the free place `at` of `state`'s table of faces, its row made by `state`'s sets
    /// as the engine makes a face's: the key it is found by.
    pub(in crate::engine) fn put_in(
        state: &mut super::super::SessionState,
        at: usize,
        id: FaceId,
    ) -> HeldFace {
        let (kind, role) = if id == DIAL_FACE {
            (FaceKind::Dial, LinkRole::Dial)
        } else {
            (FaceKind::Taken, LinkRole::Taken)
        };
        // SAFETY: `make_place` writes the place whole, the row's set columns by the sets' maker.
        let made = unsafe {
            state.faces.take(at, kind, |place, sets| {
                make_place(place, id, (TIMES, role, 0), |row| sets.make_set(at, row));
            })
        };
        assert!(made.is_some(), "a free place");
        HeldFace::new(at, id)
    }

    /// Face `id` at the first free place of `state`'s table of faces: `None` past every place.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(in crate::engine) fn add_in(
        state: &mut super::super::SessionState,
        id: FaceId,
    ) -> Option<HeldFace> {
        let at = (0..state.faces.places()).find(|at| state.faces.kind(*at).is_none())?;
        Some(put_in(state, at, id))
    }

    /// The face `face` names goes from `state`'s table of faces, as the engine takes a face out:
    /// what it still owes kept in `state`'s departed part first, then its place with its row.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(in crate::engine) fn remove_in(state: &mut super::super::SessionState, face: HeldFace) {
        // The legs of a test's gets are its own, held apart from what its faces hold.
        state.departed.remove_face(
            #[cfg(feature = "query")]
            &mut Legs::default(),
            &MatchingRead::default(),
            &mut state.faces,
            face,
        );
        if face.at() != 0 {
            state.faces.let_go(face.at());
        }
    }

    /// The row of face `id`, which `faces` holds.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(in crate::engine) fn row_in(faces: &mut FaceTable, id: FaceId) -> &mut FaceRow {
        let held = faces.held(id);
        faces.set_mut(held).expect("the table holds the face")
    }

    /// See the module documentation. Dropped before the registry whose sets it holds.
    pub(in crate::engine) struct TestFaces {
        ids: Vec<Option<FaceId>>,
        sets: Vec<MaybeUninit<RowHold>>,
    }

    impl TestFaces {
        /// The table of `made`'s places, the dial role's face at the first, its set made there.
        pub(in crate::engine) fn with_dial(made: &mut Sets) -> Self {
            let places = made.face_places();
            let mut ids = Vec::with_capacity(places);
            ids.resize(places, None);
            let mut sets = Vec::with_capacity(places);
            sets.resize_with(places, MaybeUninit::uninit);
            let mut faces = Self { ids, sets };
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
            let hold = &mut self.sets[at];
            made.make_set(at, hold);
            let role = if id == DIAL_FACE {
                LinkRole::Dial
            } else {
                LinkRole::Taken
            };
            // SAFETY: `make_set` wrote the hold and its row's set columns; the row's number and
            // life are written here once, as the engine's record writes them.
            unsafe { FaceRow::write_face(RowHold::row_at(hold.as_mut_ptr()), id, TIMES, role, 0) };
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

        /// The face `face` names goes, as the engine takes a face out: what it still owes kept in
        /// `departed` first, then the face's record with its set.
        #[cfg(any(feature = "listen", feature = "group"))]
        pub(in crate::engine) fn remove(&mut self, departed: &mut Departed, face: HeldFace) {
            // The legs of a test's gets are its own, held apart from what its faces hold.
            departed.remove_face(
                #[cfg(feature = "query")]
                &mut Legs::default(),
                &MatchingRead::default(),
                self,
                face,
            );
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
    #[cfg(any(feature = "listen", feature = "group"))]
    struct Beside<'a> {
        ids: [&'a [Option<FaceId>]; 2],
        sets: [&'a [MaybeUninit<RowHold>]; 2],
    }

    #[cfg(any(feature = "listen", feature = "group"))]
    impl OtherSets for Beside<'_> {
        fn any(&self, holds: &mut dyn FnMut(&FaceRow) -> bool) -> bool {
            self.ids.iter().zip(self.sets.iter()).any(|(ids, sets)| {
                ids.iter().zip(sets.iter()).any(|(id, set)| {
                    // SAFETY: a held place holds a whole set.
                    id.is_some() && holds(unsafe { set.assume_init_ref() })
                })
            })
        }
    }

    impl FaceSets for TestFaces {
        #[cfg(any(
            feature = "query",
            feature = "liveliness",
            feature = "declarations-synced-event",
            not(wz_round)
        ))]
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

        fn split_with(
            &mut self,
            face: HeldFace,
            with: &mut dyn FnMut(&mut FaceRow, &dyn OtherSets),
        ) -> bool {
            if self.ids.get(face.at()) != Some(&Some(face.id())) {
                return false;
            }
            #[cfg(any(feature = "listen", feature = "group"))]
            let (set, beside) = {
                let (before, rest) = self.sets.split_at_mut(face.at());
                let Some((set, after)) = rest.split_first_mut() else {
                    return false;
                };
                let beside = Beside {
                    ids: [&self.ids[..face.at()], &self.ids[face.at() + 1..]],
                    sets: [&*before, &*after],
                };
                (set, beside)
            };
            #[cfg(not(any(feature = "listen", feature = "group")))]
            let (set, beside) = match self.sets.get_mut(face.at()) {
                Some(set) => (set, NoOtherSets),
                None => return false,
            };
            // SAFETY: a held place holds a whole set.
            with(unsafe { set.assume_init_mut() }, &beside);
            true
        }

        fn held(&self, id: FaceId) -> HeldFace {
            let at = self.ids.iter().position(|held| *held == Some(id));
            HeldFace::new(at.unwrap_or(usize::MAX), id)
        }

        fn each(&self, each: &mut dyn FnMut(FaceId, &FaceRow)) {
            for (id, set) in self.ids.iter().zip(self.sets.iter()) {
                if let Some(id) = id {
                    // SAFETY: a held place holds a whole set.
                    each(*id, unsafe { set.assume_init_ref() });
                }
            }
        }

        #[cfg(feature = "liveliness")]
        fn each_mut(&mut self, each: &mut dyn FnMut(FaceId, &mut FaceRow) -> bool) {
            for (id, set) in self.ids.iter().zip(self.sets.iter_mut()) {
                if let Some(id) = id {
                    // SAFETY: a held place holds a whole set.
                    if !each(*id, unsafe { set.assume_init_mut() }) {
                        return;
                    }
                }
            }
        }
    }
}

// The legs of the session's gets in every form: one relation keyed by face, whose walks name the
// face they act on.
#[cfg(all(test, feature = "query"))]
mod leg_tests {
    use super::*;
    use wz_session_core::get_legs::LegChains;

    /// A get's handle of row `at`.
    fn get(at: u32) -> PendingGetHandle {
        PendingGetHandle::from_bits(core::num::NonZeroU32::new(at).expect("not zero"))
            .expect("an index of its own")
    }

    /// A face table that holds no face.
    struct NoFaces;

    /// `faces` as the session core's legs reach a face table.
    fn none(faces: &mut NoFaces) -> &mut dyn FaceSets {
        faces
    }

    impl FaceSets for NoFaces {
        fn set(&self, _face: HeldFace) -> Option<&FaceRow> {
            None
        }

        fn set_mut(&mut self, _face: HeldFace) -> Option<&mut FaceRow> {
            None
        }

        fn split_with(
            &mut self,
            _face: HeldFace,
            _with: &mut dyn FnMut(&mut FaceRow, &dyn OtherSets),
        ) -> bool {
            false
        }

        fn held(&self, id: FaceId) -> HeldFace {
            HeldFace::new(usize::MAX, id)
        }

        fn each(&self, _each: &mut dyn FnMut(FaceId, &FaceRow)) {}

        #[cfg(feature = "liveliness")]
        fn each_mut(&mut self, _each: &mut dyn FnMut(FaceId, &mut FaceRow) -> bool) {}
    }

    /// The legs of the session's gets as a session of the build under test holds them, each
    /// relation with its rows: counted where the tables take their memory on use, otherwise
    /// placed over rows laid out beside them, as the region lays them (`placed`). Leaked, so the
    /// rows outlive the relations.
    #[cfg(wz_on_use)]
    fn held_legs() -> &'static mut Legs {
        #[cfg(feature = "liveliness-get")]
        let liveliness_gets = SNAPSHOT_LEGS;
        #[cfg(not(feature = "liveliness-get"))]
        let liveliness_gets = 0;
        alloc::boxed::Box::leak(alloc::boxed::Box::new(counted_legs(
            wz_session_core::slot_observer::RequesterRows {
                queries: QUERY_LEGS,
                liveliness_gets,
            },
        )))
    }

    /// See the form of a build whose tables take their memory on use.
    #[cfg(not(wz_on_use))]
    fn held_legs() -> &'static mut Legs {
        /// The legs and their rows in one block, as a region keeps them.
        #[repr(C)]
        struct Laid {
            legs: Legs,
            rows: super::described::LegRows,
        }
        let layout = core::alloc::Layout::new::<Laid>();
        // SAFETY: `Laid` holds rows of at least one leg, so it is not of zero bytes.
        let at = unsafe { alloc::alloc::alloc_zeroed(layout) }.cast::<Laid>();
        let at = core::ptr::NonNull::new(at).expect("the host has the memory");
        // SAFETY: `at` is valid for a `Laid`, all zero, and leaked: the legs are written whole,
        // the rows are `MaybeUninit` (`LegRows: ZeroEmpty`), and the description is the legs'
        // at their offset with their rows at theirs, every line inside the block.
        unsafe {
            core::ptr::addr_of_mut!((*at.as_ptr()).legs).write(Legs::default());
            wz_session_core::bounded::place_seqs(
                at.cast::<u8>(),
                super::described::legs_places(
                    core::mem::offset_of!(Laid, legs),
                    core::mem::offset_of!(Laid, rows),
                )
                .seq_lines(),
            );
            &mut (*at.as_ptr()).legs
        }
    }

    /// The chains of the query legs of three faces, as their rows hold them: the dial role's, 5
    /// and 6; no other face holds one.
    #[derive(Default)]
    struct Chains {
        dial: FaceLegs,
        five: FaceLegs,
        six: FaceLegs,
    }

    impl LegChains<FaceId> for Chains {
        fn chain_of(&mut self, face: FaceId) -> Option<&mut LegChain> {
            match face {
                DIAL_FACE => Some(&mut self.dial.queries),
                5 => Some(&mut self.five.queries),
                6 => Some(&mut self.six.queries),
                _ => None,
            }
        }
    }

    /// The loss of a face ends the legs of its chain alone, each get handed back once for each leg
    /// it had there, and leaves its chain empty; a get its row retired is forgotten on every face,
    /// out of each face's chain. Turned red by a loss that ends another face's legs or leaves one of
    /// its own, or by a forget that keeps a face's leg or leaves it in the face's chain.
    #[test]
    fn a_lost_face_ends_its_own_legs_and_a_retired_get_leaves_every_face() {
        let legs = held_legs();
        let mut faces = Chains::default();
        let id = wz_session_core::wire_id::request_id_at(1, 0);
        let other = wz_session_core::wire_id::request_id_at(1, 1);
        assert!(legs
            .queries
            .hold(&mut faces.dial.queries, DIAL_FACE, id, get(1)));
        assert!(legs.queries.hold(&mut faces.five.queries, 5, id, get(1)));
        assert!(legs.queries.hold(&mut faces.five.queries, 5, other, get(2)));
        let mut ended: [Option<PendingGetHandle>; 2] = [None; 2];
        let mut count = 0;
        legs.end_every_leg_of(&mut faces.five, |handed| {
            if let Some(slot) = ended.get_mut(count) {
                *slot = Some(handed);
            }
            count += 1;
        });
        assert_eq!(count, 2, "face 5's two legs, each once");
        assert!(ended.contains(&Some(get(1))) && ended.contains(&Some(get(2))));
        assert!(
            faces.five.queries.is_empty(),
            "the lost face's chain is empty"
        );
        assert_eq!(
            legs.queries.get_of(&faces.dial.queries, id),
            Some(get(1)),
            "CONTROL: the dial role's face keeps its leg"
        );
        assert!(legs.queries.hold(&mut faces.six.queries, 6, id, get(1)));
        assert_eq!(legs.queries.forget(get(1), &mut faces), 2);
        assert!(legs.queries.is_empty(), "the retired get has no leg left");
        assert!(faces.dial.queries.is_empty() && faces.six.queries.is_empty());
    }

    /// The legs on faces that went are let go of with no end handed back, and the faces kept keep
    /// theirs. Turned red by a let-go that keeps a gone face's leg or takes a kept face's.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn the_legs_of_faces_that_went_are_let_go_of() {
        let legs = held_legs();
        let mut faces = Chains::default();
        let id = wz_session_core::wire_id::request_id_at(1, 0);
        assert!(legs
            .queries
            .hold(&mut faces.dial.queries, DIAL_FACE, id, get(1)));
        assert!(legs.queries.hold(&mut faces.five.queries, 5, id, get(1)));
        legs.let_go_of(|face| face != DIAL_FACE);
        assert_eq!(legs.queries.len(), 1);
        assert_eq!(legs.queries.get_of(&faces.dial.queries, id), Some(get(1)));
    }

    /// A leg is asked only of a face the face table holds, or of the session's own queryables,
    /// which no face is, and is held only there: a leg of the session's own queryables lies in the
    /// chain the legs keep, found and ended by its id. Turned red by `asks` or a hold
    /// answering a face the table does not hold, or by a leg of the session's own that its reply or
    /// its Final does not find.
    #[test]
    fn a_leg_is_asked_only_of_a_face_held() {
        assert!(!asks(&NoFaces, DIAL_FACE), "no face is held");
        let legs = held_legs();
        let id = wz_session_core::wire_id::request_id_at(1, 0);
        assert!(
            !legs.hold(GetKind::Query, none(&mut NoFaces), DIAL_FACE, id, get(1), 1),
            "no row holds the face's chain"
        );
        assert!(legs.queries.is_empty());
        #[cfg(feature = "local-queryable")]
        {
            assert!(
                asks(&NoFaces, LOCAL_FACE),
                "the session's own queryables are always asked"
            );
            assert!(legs.hold(
                GetKind::Query,
                none(&mut NoFaces),
                LOCAL_FACE,
                id,
                get(1),
                1
            ));
            assert_eq!(legs.own_get_of(id), Some(get(1)));
            assert_eq!(legs.end_own_leg(id), Some(get(1)));
            assert_eq!(legs.own_get_of(id), None, "its one Final ended it");
        }
    }

    /// A leg is held in the relation of its get's kind, by the one hold of both: a face the table
    /// does not hold holds neither kind, the session's own queryables hold a query's leg and no
    /// snapshot's, and each relation answers its own room. Turned red by a hold or a forget that
    /// reads the other kind's relation (a snapshot's leg held, or let go of, among the queries').
    #[test]
    fn a_leg_is_held_in_the_relation_of_its_kind() {
        let legs = held_legs();
        let id = wz_session_core::wire_id::request_id_at(1, 0);
        assert!(legs.has_room(GetKind::Query));
        assert_eq!(
            legs.has_room(GetKind::Snapshot),
            cfg!(feature = "liveliness-get"),
            "a build that asks for no snapshot has no room for one"
        );
        assert!(!legs.hold(
            GetKind::Snapshot,
            none(&mut NoFaces),
            DIAL_FACE,
            id,
            get(1),
            1
        ));
        assert_eq!(
            legs.forget_on(GetKind::Snapshot, none(&mut NoFaces), DIAL_FACE, get(1)),
            0
        );
        #[cfg(feature = "local-queryable")]
        {
            assert!(
                !legs.hold(
                    GetKind::Snapshot,
                    none(&mut NoFaces),
                    LOCAL_FACE,
                    id,
                    get(2),
                    1
                ),
                "the session's own queryables answer no snapshot"
            );
            assert!(legs.queries.is_empty());
            assert!(
                legs.hold(
                    GetKind::Query,
                    none(&mut NoFaces),
                    LOCAL_FACE,
                    id,
                    get(1),
                    1
                ),
                "CONTROL: they answer a query"
            );
            assert_eq!(
                legs.forget_on(GetKind::Snapshot, none(&mut NoFaces), LOCAL_FACE, get(1)),
                0,
                "a snapshot's forget leaves the query's leg"
            );
            assert_eq!(
                legs.forget_on(GetKind::Query, none(&mut NoFaces), LOCAL_FACE, get(1)),
                1
            );
            assert!(legs.queries.is_empty());
        }
    }
}

// The registry's own tests build it from an arena, as a build that lays its arena out at the open
// does; a build of the region's form is held by the region's tests (`crate::tests::region`). Each
// test builds the registry of the build under test, so those of faces beside the dial role's are
// built where the build takes such faces (`listen`, `group`).
#[cfg(all(test, wz_lent))]
mod tests {
    //! Each face's set is lent its rows from its place's span of the session's arena as the face is
    //! made: the session takes no memory but its arena.
    #[cfg(any(feature = "listen", feature = "group"))]
    use super::test_faces::{add_in, remove_in, row_in};
    use super::test_faces::{put_in, TestFaces};
    use super::*;
    use crate::arena::{AllocatorMemory, SessionArena};
    use wz_session_core::bounded::{seq_rows, BoundedVec, RowCounts, SeqPlace};
    use wz_session_core::peer_tables::{PeerPoolRows, PeerRows, PeerTables};
    use wz_session_core::reply_stage::FinalStaging;
    use wz_session_core::sample::QosLevel;
    use wz_session_core::slot_observer::RequesterRows;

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
            <CoopSinks as ObserverSinks>::Declared,
        >());
        assert!(!core::mem::needs_drop::<
            <CoopSinks as ObserverSinks>::Undeclared,
        >());
    }

    /// A build that asks no query keeps no leg of a get for a face: what the fan of a face reads of
    /// the session's gets is of no size and holds nothing to drop. Turned red by a view of legs
    /// chosen for such a build.
    #[cfg(not(feature = "query"))]
    #[test]
    fn without_query_a_face_keeps_no_table_of_gets() {
        assert_eq!(core::mem::size_of::<FaceAsks<'static>>(), 0);
        assert!(!core::mem::needs_drop::<FaceAsks<'static>>());
    }

    /// A session's state, its parts lent their tables from `arena` and its keys kept in the key
    /// arena lent from it, and that arena: the state first, so its tables go before the memory they
    /// lie in.
    struct Held {
        state: super::super::SessionState,
        arena: SessionArena,
    }

    /// A registry whose arena lends the tables of `faces` faces, one row of each table, and pools
    /// of sixteen rows of each kind.
    fn held(faces: usize) -> Held {
        held_with(
            faces,
            PeerPoolRows {
                aliases: 16,
                remote_decls: 16,
                interests: 16,
            },
        )
    }

    /// A registry whose arena lends the tables of `faces` faces, one row of each table, and the
    /// pools `pools` states, which a registry of more than one face shares.
    fn held_with(faces: usize, pools: PeerPoolRows) -> Held {
        held_as(faces, pools, true)
    }

    /// [`held_with`], the first of the faces' tables the dial face's when `dial`, and with no
    /// dial every one of them kept for the faces to come.
    fn held_as(faces: usize, pools: PeerPoolRows, dial: bool) -> Held {
        try_held_as(faces, pools, dial, observer_rows()).expect("the arena has the rows")
    }

    /// The session's state [`held_as`] opens, the application's tables and lists lent `rows`, each
    /// part written at its place in this frame and read out of it into the state as the engine's is
    /// made (`test_faces::state_of`), or why the open refused it.
    fn try_held_as(
        faces: usize,
        pools: PeerPoolRows,
        dial: bool,
        rows: wz_session_core::session_tables::TableRows,
    ) -> Result<Held, LendRefused> {
        let mut arena =
            SessionArena::of_bytes(1 << 20, &AllocatorMemory).expect("the host has the memory");
        let keys = arena
            .arena_mut()
            .lend_keys(4096, SessionLimits::defaults().max_keyexpr_bytes_held())
            .expect("the arena holds the key arena");
        let mut app = MaybeUninit::<AppHold>::uninit();
        #[cfg(feature = "query")]
        let mut gets = MaybeUninit::<Legs>::uninit();
        let mut departed = MaybeUninit::<Departed>::uninit();
        let mut table = MaybeUninit::<FaceTable>::uninit();
        // SAFETY: the places are this frame's, aligned and valid for writes, and nothing else
        // reaches them; on `Ok` a whole value lies in each, read out of it once.
        let state = unsafe {
            PartsAt {
                app: NonNull::from(&mut app).cast::<AppHold>(),
                #[cfg(feature = "query")]
                gets: NonNull::from(&mut gets).cast::<Legs>(),
                departed: NonNull::from(&mut departed).cast::<Departed>(),
                faces: NonNull::from(&mut table).cast::<FaceTable>(),
            }
            .init(
                &SessionLimits::defaults(),
                arena.arena_mut(),
                keys,
                RegistryRows {
                    app: rows,
                    gets: test_gets(faces),
                    peers: test_peers(faces, pools, dial),
                },
            )?;
            #[cfg(feature = "query")]
            let gets = gets.assume_init();
            #[cfg(not(feature = "query"))]
            let gets = super::super::NoGets;
            super::test_faces::state_of(
                app.assume_init(),
                departed.assume_init(),
                table.assume_init(),
                keys,
                gets,
            )
        };
        Ok(Held { state, arena })
    }

    /// The application's rows a test's registry is lent: a row for a liveliness subscriber, which
    /// the tests of retractions declare.
    fn observer_rows() -> wz_session_core::session_tables::TableRows {
        wz_session_core::session_tables::TableRows {
            liveliness_subscribers: 1,
            ..Default::default()
        }
    }

    /// The tables of gets a test's registry of `faces` faces is lent: one row each.
    fn test_gets(faces: usize) -> GetTables {
        GetTables {
            rows: RequesterRows {
                queries: 1,
                liveliness_gets: 0,
            },
            tables: faces + usize::from(cfg!(feature = "local-queryable")),
        }
    }

    /// The rows of the tables of each of `faces` faces a test's registry is lent, and its pools:
    /// one of each table, and no reply staged, as the engine's plan lends none
    /// (`arena::peer_rows`).
    fn test_peers(faces: usize, pools: PeerPoolRows, dial: bool) -> FacePeers {
        FacePeers {
            rows: PeerRows {
                pending_declares: 1,
                replies: 0,
                reply_bytes: 0,
                finals: 1,
            },
            tables: faces,
            pools,
            dial,
        }
    }

    /// The counts the registry's own lines are lent for a test's registry of `faces` faces.
    fn registry_counts(faces: usize, pools: PeerPoolRows) -> RowCounts {
        let rows = observer_rows();
        let peers = test_peers(faces, pools, true);
        super::super::CoopTables::row_counts(&rows)
            .and(&App::list_counts(&SessionLimits::defaults()).expect("the build's watchers"))
            .with(RowCount::OwedTokens, peers.owed_tokens())
    }

    /// Hold what a walk lent through `lines` at `base`, a value of `size` bytes, to the lines:
    /// each sequence lies inside the value and no two share a place, each table holds its line's
    /// count, its rows lie at the offset the count of the lines before it says from the first
    /// table's, and no two tables' rows meet. Answers where the first table's rows lie, none where
    /// the build describes no table, and the bytes every line took.
    fn laid_as_described(
        base: *const u8,
        size: usize,
        lines: &[SeqPlace],
        counts: &RowCounts,
    ) -> (Option<usize>, usize) {
        let seq = core::mem::size_of::<BoundedVec<u8, 1, RowPolicy>>();
        let base = NonNull::new(base.cast_mut()).expect("a value lies somewhere");
        let mut first = None;
        let mut offset = 0;
        let mut spans: Vec<(core::ops::Range<usize>, core::ops::Range<usize>)> = Vec::new();
        for line in lines {
            // SAFETY: each line names a sequence of the value at `base` that a walk lent its rows,
            // and nothing writes the value during the call.
            let (at, room) = unsafe { seq_rows(base, line) };
            let at = at.expect("a lent table has rows").as_ptr() as usize;
            let start = *first.get_or_insert(at);
            assert_eq!(
                at - start,
                offset,
                "the rows lie where the count of the lines before says"
            );
            assert_eq!(room as usize, counts.of(line), "the table holds its count");
            let span = Arena::stride_bytes(counts.of(line), line.stride as usize).expect("small");
            let place = line.seq as usize..line.seq as usize + seq;
            assert!(place.end <= size, "a sequence lies in what is described");
            for (other_place, other_rows) in &spans {
                assert!(
                    place.end <= other_place.start || other_place.end <= place.start,
                    "no two lines name one sequence"
                );
                assert!(
                    at + span <= other_rows.start || other_rows.end <= at,
                    "no two tables' rows meet"
                );
            }
            spans.push((place, at..at + span));
            offset += span;
        }
        (first, offset)
    }

    /// Whether a face's set is lent a row of `Final`s: a build that answers no query owes its
    /// peers none (`Dispatch::pin_request`), so a set's description has no line of them
    /// (`described`) and their stage has no room. A test that marks a set as a face's holds it by
    /// what the face's peer declares, which every build keeps.
    const OWES_FINALS: bool = cfg!(feature = "queryable");

    /// The face's peer tables hold one `Final`, have no room for a second, and have room again
    /// once what is owed is taken: the rows the arena lent stay with the table. A build that
    /// answers no query describes no `Final` of a face's (`described`), whose stage then has no
    /// room.
    fn holds_one_final(face: &mut FaceRow) {
        if !OWES_FINALS {
            assert!(
                !face.peer.finals.has_room(),
                "no Final is owed where nothing answers a query"
            );
            return;
        }
        assert!(face.peer.finals.has_room(), "a row was lent");
        face.peer.finals.owe(1, QosLevel::DEFAULT);
        assert!(!face.peer.finals.has_room(), "the one row holds the Final");
        assert_eq!(face.peer.finals.take_owed().len(), 1);
        assert!(
            face.peer.finals.has_room(),
            "taking what is owed keeps the row"
        );
    }

    /// Declare a subscriber `sub` on `key` in `set`, a face's set, as its peer's declaration is
    /// dispatched against the application's half `app`.
    fn declare_on(app: &mut App, set: &mut FaceRow, sub: u64, key: &str) {
        use wz_session_core::declare_build::build_declare_subscriber;

        let peer = &mut set.peer;
        let declare = build_declare_subscriber(sub, 0, Some(key)).expect("a declaration");
        app.remote_subscribers.dispatch_declare(
            &mut peer.remote_subscribers,
            &declare.body,
            peer.subscribers.mapping_spaces(),
        );
    }

    /// Where the first row lies of the set at `set`, lent `counts`; none where the build
    /// describes no line of a set.
    fn first_row(set: &FaceRow, counts: &RowCounts) -> Option<usize> {
        laid_as_described(
            (set as *const FaceRow).cast::<u8>(),
            core::mem::size_of::<FaceRow>(),
            super::described::ROW_LINES.seq_lines(),
            counts,
        )
        .0
    }

    /// The dial role's face's set is lent its rows where its record lies, from its place's span:
    /// its peer's tables hold a Final, refuse a second, and have room again once it is taken, and
    /// its rows lie at the start of that span. Turned red by a set built of no rows
    /// (`SetSource::build` lending nothing), whose stage has no room, or by a span read off
    /// another place.
    #[test]
    fn the_dial_faces_set_is_lent_its_rows_from_its_places_span() {
        let pools = PeerPoolRows {
            aliases: 16,
            remote_decls: 16,
            interests: 16,
        };
        let mut held = held_with(1, pools);
        let mut faces = TestFaces::with_dial(held.state.faces.maker_mut());
        let counts = test_peers(1, pools, true).rows.counts();
        if let Some(row) = first_row(faces.of(DIAL_FACE), &counts) {
            assert_eq!(Some(row), held.state.faces.maker().source.span_start(0));
        }
        holds_one_final(faces.of(DIAL_FACE));
        drop(faces);
    }

    /// What the arena's plan reports of the build's registry is the registry's description read by
    /// part: each part the lines of the counts it names, every other line lent none under them,
    /// each what its table's own description counts, and together what the open's walk lends; no
    /// line of the legs of the session's gets, which the state's gets' part holds;
    /// a set's peer's tables the set's lines of their counts, which no line of the registry's
    /// describes: each face's record holds its set. Turned red by a part read off other lines than
    /// the ones the open walks, by a line of sets or of marks left in the registry's description,
    /// by legs a set describes, or by a peer's part without the row its side composes keys in.
    #[test]
    fn the_plans_parts_of_the_registry_are_the_lines_of_their_counts() {
        let takes_faces = cfg!(any(feature = "listen", feature = "group"));
        let faces = if takes_faces { 3 } else { 1 };
        let pools = PeerPoolRows {
            aliases: 16,
            remote_decls: 16,
            interests: 16,
        };
        let held = held_as(faces, pools, true);
        let counts = registry_counts(faces, pools);
        // One walk of each description, the application's half's first, from one lender: the rows
        // of what the faces that went owe follow the application's.
        let (first_app, app_walked) = laid_as_described(
            (&held.state.app as *const AppHold).cast::<u8>(),
            core::mem::size_of::<AppHold>(),
            AppHold::LINES.seq_lines(),
            &counts,
        );
        let (first_departed, departed_walked) = laid_as_described(
            (&held.state.departed as *const Departed).cast::<u8>(),
            core::mem::size_of::<Departed>(),
            Departed::LINES.seq_lines(),
            &counts,
        );
        if let (Some(app), Some(departed)) = (first_app, first_departed) {
            assert_eq!(
                departed - app,
                app_walked,
                "the departed part's rows follow the application's half's"
            );
        }
        let walked = app_walked + departed_walked;
        let watchers =
            App::decl_watcher_rows(&SessionLimits::defaults()).expect("the build's watchers");
        let lists = registry_bytes(&RowCounts::NONE.with(RowCount::DeclWatchers, watchers));
        assert_eq!(
            lists,
            App::arena_bytes(watchers),
            "the lists are the engine's own observer's"
        );
        let tables_rows = observer_rows();
        let tables = registry_bytes(&super::super::CoopTables::row_counts(&tables_rows));
        assert_eq!(
            tables,
            CoopTables::arena_bytes(&tables_rows),
            "the tables are the session's one table set"
        );
        assert_eq!(
            registry_row_bytes(RowCount::FaceSets),
            None,
            "no table of sets: each face's record holds its own"
        );
        assert_eq!(
            registry_row_bytes(RowCount::HeldSets),
            None,
            "no marks: the face table says which face holds each place"
        );
        #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
        assert_eq!(
            registry_row_bytes(RowCount::OwedTokens),
            Some(core::mem::size_of::<
                wz_session_core::declare::liveliness_subscriber::PeerTokens<RowPolicy>,
            >())
        );
        #[cfg(not(all(feature = "liveliness", any(feature = "listen", feature = "group"))))]
        assert_eq!(registry_row_bytes(RowCount::OwedTokens), None);
        let gets = test_gets(faces);
        assert_eq!(
            registry_bytes(&gets.legs().counts()),
            Some(0),
            "no line of the registry's is the legs': they are the state's gets' part"
        );
        #[cfg(feature = "query")]
        {
            let legs = leg_bytes(gets.legs()).expect("small");
            let shares = leg_bytes(gets.rows).expect("small") * gets.tables;
            assert!(legs <= shares, "the plan's shares hold the one relation");
        }
        let peers = test_peers(faces, pools, true);
        let owed = registry_row_bytes(RowCount::OwedTokens).map_or(0, |stride| {
            Arena::stride_bytes(peers.owed_tokens(), stride).expect("small")
        });
        assert_eq!(
            lists.expect("small") + tables.expect("small") + owed,
            walked,
            "the parts add up to what the open's walk lent"
        );
        assert_eq!(
            set_peer_bytes(peers.rows),
            PeerTables::<RowPolicy>::arena_bytes(PeerRows {
                finals: if cfg!(feature = "queryable") {
                    peers.rows.finals
                } else {
                    0
                },
                ..peers.rows
            }),
            "a face's peer tables are the set's lines of the peer's counts and its compose row"
        );
    }

    /// The tokens the faces that went owe lie where the state's departed part holds them: one
    /// walk of its own description at that place, its table lent a row for each row of the
    /// session's token pool, and nothing of the registry's description lends one. Turned red by the
    /// owed tokens' line left in another description or lent another count.
    #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
    #[test]
    fn the_owed_tokens_are_lent_at_the_departed_part_exactly_their_line() {
        let pools = PeerPoolRows {
            aliases: 16,
            remote_decls: 16,
            interests: 16,
        };
        let held = held_as(3, pools, true);
        let owed = test_peers(3, pools, true).owed_tokens();
        let counts = RowCounts::NONE.with(RowCount::OwedTokens, owed);
        let (first, walked) = laid_as_described(
            (&held.state.departed as *const Departed).cast::<u8>(),
            core::mem::size_of::<Departed>(),
            Departed::LINES.seq_lines(),
            &counts,
        );
        assert!(first.is_some(), "CONTROL: the owed tokens are lent rows");
        let stride = registry_row_bytes(RowCount::OwedTokens).expect("a line of owed tokens");
        assert_eq!(
            Some(walked),
            Arena::stride_bytes(owed, stride),
            "the walk lent a row for each row of the token pool"
        );
        assert_eq!(
            held.state.departed.owed.len(),
            0,
            "CONTROL: nothing owed yet"
        );
    }

    /// The legs of the session's gets lie where the state's gets' part holds them: one walk of the
    /// legs' own description at that place, each relation lent its count of legs on every face, and
    /// the bytes the walk lent what the plan reports of them. Turned red by a line of the legs'
    /// left in the registry's description, by a relation lent another count, or by a plan's part
    /// read off lines other than the ones the legs are lent by.
    #[cfg(feature = "query")]
    #[test]
    fn the_legs_are_lent_at_the_gets_part_exactly_their_lines() {
        let faces = if cfg!(any(feature = "listen", feature = "group")) {
            3
        } else {
            1
        };
        let held = held(faces);
        let rows = test_gets(faces).legs();
        let (first, walked) = laid_as_described(
            (&held.state.gets as *const Legs).cast::<u8>(),
            core::mem::size_of::<Legs>(),
            super::described::LEGS_LINES.seq_lines(),
            &rows.counts(),
        );
        assert!(first.is_some(), "CONTROL: the legs are lent rows");
        assert_eq!(
            Some(walked),
            leg_bytes(rows),
            "the plan reports what the walk lent"
        );
    }

    /// What builds each face's set lies where the state's sets' part holds it: as many places as
    /// the plan counts sets, a span reserved for each place whose face has a peer, of one peer's
    /// tables' bytes, back to back from the first such place, and a face made through the part at
    /// the last place is lent its rows from that place's span. Turned red by a part that keeps
    /// another count of places than the plan's, a span for the dial role's place of a session that
    /// dials nothing, or spans of another size than one peer's tables.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn the_sets_part_holds_a_span_for_each_place_the_plan_counts() {
        let pools = PeerPoolRows {
            aliases: 16,
            remote_decls: 16,
            interests: 16,
        };
        let span = set_peer_bytes(test_peers(3, pools, true).rows)
            .and_then(Arena::span)
            .expect("a peer's tables have bytes");
        for dial in [true, false] {
            let mut held = held_as(3, pools, dial);
            let peers = test_peers(3, pools, dial);
            let places = held.state.faces.maker().face_places();
            assert_eq!(places, peers.sets(), "the plan's places, dial {dial}");
            assert_eq!(
                held.state.faces.maker().source.span_start(0).is_some(),
                dial,
                "the dial role's place has a span where the session dials"
            );
            let first = usize::from(!dial);
            let start = held
                .state
                .faces
                .maker()
                .source
                .span_start(first)
                .expect("a place whose face has a peer");
            let last = places - 1;
            let mut faces = TestFaces::with_dial(held.state.faces.maker_mut());
            let face = faces.put(held.state.faces.maker_mut(), last, 5);
            assert_eq!(face.at(), last, "CONTROL: the last place");
            if let Some(row) = first_row(faces.of(5), &peers.rows.counts()) {
                assert_eq!(
                    row,
                    start + (last - first) * span,
                    "the last place's span, one peer's tables past the one before, dial {dial}"
                );
            }
            holds_one_final(faces.of(5));
            drop(faces);
        }
    }

    /// The walk refuses a count past a line's room as a table past its bound: an open that counts
    /// one subscription past the build's bound of the application's one table of entities, whose
    /// rows the subscriptions are (`SUBSCRIBER_ROWS`, the subscriptions' bound and, where the
    /// build lays them out, the other kinds' beside them), is refused. No row of another kind is
    /// counted, so the line is lent the subscriptions alone whichever count it reads. The CONTROL
    /// is the same open counting the table's own rows. Turned red by an entities' line of another
    /// room, or by a walk that lends a line past its room.
    #[test]
    fn a_count_past_a_lines_room_refuses_the_open() {
        use wz_session_core::session_tables::{TableRows, SUBSCRIBER_ROWS};

        let pools = PeerPoolRows {
            aliases: 16,
            remote_decls: 16,
            interests: 16,
        };
        let past = SUBSCRIBER_ROWS + 1;
        let rows = TableRows {
            subscribers: past,
            ..TableRows::default()
        };
        assert!(matches!(
            try_held_as(1, pools, true, rows),
            Err(LendRefused::OverCeiling { rows, ceiling })
                if rows == past && ceiling == SUBSCRIBER_ROWS
        ));
        assert!(
            try_held_as(1, pools, true, observer_rows()).is_ok(),
            "CONTROL: an open that counts none"
        );
    }

    /// A face's set takes the keys of what its peer declares in the session's key arena, and gives
    /// them back with the face's record. The CONTROL is the key the subscriber holds before the
    /// faces go. Turned red by a record whose set is not released as it goes (`let_go_set`).
    #[test]
    fn a_faces_record_gives_back_the_keys_its_set_held() {
        let mut held = held(1);
        let mut faces = TestFaces::with_dial(held.state.faces.maker_mut());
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

    /// The application's half is a value of its own beside the registry: dropped, it gives back
    /// the keys its tables kept in the session's key arena, by its own drop, while the registry
    /// stands. The CONTROL is the key the declaration holds before the drop. Turned red by a hold
    /// whose drop does not let its tables go (`AppHold`'s `Drop` not calling `let_go`), whose key
    /// then stays counted.
    #[test]
    fn the_applications_half_gives_back_its_keys_as_it_drops_apart_from_the_registry() {
        let pools = PeerPoolRows {
            aliases: 16,
            remote_decls: 16,
            interests: 16,
        };
        let rows = wz_session_core::session_tables::TableRows {
            keyexprs: 1,
            ..observer_rows()
        };
        let mut held = try_held_as(1, pools, true, rows).expect("the arena has the rows");
        held.state
            .app
            .tables
            .declare_keyexpr("demo/app/half")
            .expect("a row for the key");
        assert!(
            held.state.keys.counts().used > 0,
            "CONTROL: the declaration keeps its key in the session's key arena"
        );
        // Bound in the reverse of the order they go in: the application's half here, the rest at
        // the end of the scope, the state's other parts before the arena their tables were lent from.
        let Held {
            state,
            arena: _arena,
        } = held;
        let SessionState {
            keys,
            matching,
            app,
            ..
        } = state;
        drop(app);
        assert_eq!(
            keys.counts().used,
            0,
            "the key went with the application's half"
        );
        assert_eq!(
            matching.written(),
            0,
            "the faces' writes stand apart from it, untouched"
        );
    }

    /// Each face's set is lent its rows from its own place's span, reserved at the open: faces that
    /// come take nothing more of the session's arena, a face at place 2 is lent that place's span
    /// whichever face came first, and a face that takes a place after another went is lent that
    /// place's span again. Turned red by spans lent from the arena as faces come (the high-water
    /// mark moves), by a span index that counts the places another way, or by a set lent no rows.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn each_faces_set_is_lent_from_its_places_own_span() {
        let pools = PeerPoolRows {
            aliases: 16,
            remote_decls: 16,
            interests: 16,
        };
        let mut held = held_with(3, pools);
        let counts = test_peers(3, pools, true).rows.counts();
        let mut faces = TestFaces::with_dial(held.state.faces.maker_mut());
        let lent = held.arena.arena_mut().high_water();
        let late = faces.put(held.state.faces.maker_mut(), 2, 6);
        let early = faces.put(held.state.faces.maker_mut(), 1, 5);
        assert_eq!(
            held.arena.arena_mut().high_water(),
            lent,
            "faces that come take nothing more of the arena"
        );
        for (at, id) in [(0, DIAL_FACE), (1, 5), (2, 6)] {
            if let Some(row) = first_row(faces.of(id), &counts) {
                assert_eq!(
                    Some(row),
                    held.state.faces.maker().source.span_start(at),
                    "face {id} at its place's span"
                );
            }
            holds_one_final(faces.of(id));
        }
        faces.remove(&mut held.state.departed, early);
        let next = faces
            .add(held.state.faces.maker_mut(), 7)
            .expect("the place the face left");
        assert_eq!(next.at(), 1, "the first free place");
        if let Some(row) = first_row(faces.of(7), &counts) {
            assert_eq!(
                Some(row),
                held.state.faces.maker().source.span_start(1),
                "the same span again"
            );
        }
        holds_one_final(faces.of(7));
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
    /// Turned red by a set whose key arena names no pool of the session's or by a face
    /// whose rows stay in the pool after it went.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn every_face_keeps_what_its_peer_declares_and_gives_back_its_rows_as_it_goes() {
        use wz_session_core::key_arena::block_bytes;

        let mut held = held(3);
        let mut faces = TestFaces::with_dial(held.state.faces.maker_mut());
        let five = faces
            .add(held.state.faces.maker_mut(), 5)
            .expect("a free place");
        faces
            .add(held.state.faces.maker_mut(), 6)
            .expect("a free place");
        let key = "demo/declared/k";
        let block = block_bytes(key.len()).expect("a short key");
        for (held_before, id) in [DIAL_FACE, 5, 6].into_iter().enumerate() {
            declare_on(&mut held.state.app, faces.of(id), 1, key);
            let peer = &faces.of(id).peer;
            assert!(
                peer.remote_subscribers.has_matching(key),
                "face {id}: its peer's subscriber is held"
            );
            assert_eq!(peer.remote_subscribers.refusals(), 0, "face {id}");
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
                .subscribers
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
        assert_eq!(held.state.keys.counts().used, 2 * block);
        drop(faces);
        assert_eq!(used(held.state.faces.maker()), 0);
    }

    /// The tokens of the faces that went are owed apart, their rows kept in the session's token
    /// pool, and retracted in the order the faces went, each face's in ascending id; the face that
    /// takes a place after one went holds none of them. Where the round is kept they are handed
    /// through it, and the CONTROL is a retraction refused for room, which hands nothing and keeps
    /// every token owed. Where the read hands each token itself it takes them one at a time
    /// (`Departed::take_lost_token`), and the CONTROL is that the session still owes them once both
    /// faces went. Turned red by tokens dropped as their face goes rather than owed
    /// (`Departed::owe_tokens_of`), by owed rows given back to the pool before they are retracted,
    /// or by a retraction in another order.
    #[cfg(all(
        feature = "std",
        feature = "liveliness",
        any(feature = "listen", feature = "group")
    ))]
    #[test]
    fn the_tokens_of_faces_that_went_are_owed_apart_in_the_order_the_faces_went() {
        use std::sync::{Arc, Mutex};
        use wz_capi_port::{LivelinessSink, WireKey};
        use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
        use wz_session_core::declare_build::build_declare_token;
        use wz_session_core::session_tables::KeyForm;

        let mut held = held(3);
        put_in(&mut held.state, 0, DIAL_FACE);
        let heard: Arc<Mutex<Vec<(String, u64)>>> = Arc::default();
        let into = Arc::clone(&heard);
        held.state
            .app
            .tables
            .declare_liveliness_subscriber(
                "demo/**",
                false,
                KeyForm::default(),
                crate::engine::LivelinessRow::new(
                    WireKey::literal().into_anchor(),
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
            add_in(&mut held.state, id).expect("a free place");
        }
        for (id, tokens) in [(5, [3_u64, 1]), (6, [4, 2])] {
            let delivery = &mut held.state.delivery;
            let peer = &mut row_in(&mut held.state.faces, id).peer;
            for token in tokens {
                let key = std::format!("demo/{id}/{token}");
                let declare = build_declare_token(token, 0, Some(&key)).expect("a declaration");
                let (_, subscribers) = held.state.app.tables.liveliness_mut();
                peer.tokens.dispatch_declare_historical(
                    subscribers,
                    delivery,
                    &declare.body,
                    peer.subscribers.mapping_spaces(),
                    false,
                );
            }
            assert_eq!(peer.tokens.count(), 2, "face {id} holds its peer's tokens");
        }
        // The appearances are handed out, so the round has room for the retractions.
        #[cfg(wz_round)]
        {
            // SAFETY: this thread is the round's one writer.
            unsafe { held.state.delivery.round.seal() };
            assert!(held.state.delivery.round.deliver(), "the appearances");
        }
        let tokens_used =
            |made: &Sets| made.source.pool_counts().expect("shared pools").tokens.used;
        for id in [5, 6] {
            held.state.departed.lose_tokens(&mut held.state.faces, id);
            let face = held.state.faces.held(id);
            remove_in(&mut held.state, face);
        }
        assert_eq!(
            held.state.departed.owed.len(),
            2,
            "each face's tokens owed apart"
        );
        assert_eq!(
            tokens_used(held.state.faces.maker()),
            4,
            "their rows kept in the session's pool"
        );
        #[cfg(wz_round)]
        assert!(
            !Dispatch::over(&mut held.state).retract_owed(&mut || false),
            "CONTROL: no room, so still owed"
        );
        #[cfg(not(wz_round))]
        assert!(
            held.state.departed.retracting(&held.state.faces),
            "CONTROL: the faces that went still owe their tokens"
        );
        assert!(heard.lock().unwrap().is_empty(), "CONTROL: nothing handed");
        let next = add_in(&mut held.state, 7).expect("the place a face left");
        assert_eq!(next.at(), 1, "the first place a face left");
        assert_eq!(
            row_in(&mut held.state.faces, 7).peer.tokens.count(),
            0,
            "the face that comes holds none of the tokens owed"
        );
        #[cfg(wz_round)]
        {
            assert!(
                Dispatch::over(&mut held.state).retract_owed(&mut || true),
                "every token retracted"
            );
            // SAFETY: this thread is the round's one writer.
            unsafe { held.state.delivery.round.seal() };
            assert!(held.state.delivery.round.deliver(), "the retractions");
        }
        // The read hands each token it takes to the subscribers itself; here the test is that
        // read, and the subscriber's sink is told nothing.
        #[cfg(not(wz_round))]
        {
            let mut news = wz_session_core::declare::liveliness_subscriber::TokenNews::default();
            while held.state.departed.take_lost_token(
                &held.state.matching,
                &mut held.state.faces,
                &mut news,
            ) {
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
            assert!(
                !held.state.departed.retracting(&held.state.faces),
                "every token retracted"
            );
        }
        assert_eq!(
            *heard.lock().unwrap(),
            [
                ("demo/5/1".to_owned(), 1),
                ("demo/5/3".to_owned(), 3),
                ("demo/6/2".to_owned(), 2),
                ("demo/6/4".to_owned(), 4),
            ],
            "in the order the faces went, each face's in ascending id"
        );
        assert!(
            held.state.departed.owed.is_empty(),
            "nothing is owed any more"
        );
        assert_eq!(
            tokens_used(held.state.faces.maker()),
            0,
            "and their rows went back"
        );
    }

    /// The faces other than the one a call acts on, which its matching verdicts count, are the
    /// other faces the table holds: the dial role's where the call is another face's, and none that
    /// went. Turned red by others that count the caller's set, leave out the dial role's, or read a
    /// place no face holds.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn the_other_faces_of_a_call_are_the_other_faces_held() {
        let mut held = held(3);
        put_in(&mut held.state, 0, DIAL_FACE);
        let five = add_in(&mut held.state, 5).expect("a free place");
        let six = add_in(&mut held.state, 6).expect("a free place");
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
            hand.with_face(face, false, &mut |_, _, _, _, others| {
                let has = |key: &str| {
                    others.any(&mut |set| set.peer.remote_subscribers.has_matching(key))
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
        let mut held = held(1);
        put_in(&mut held.state, 0, DIAL_FACE);
        Dispatch::over(&mut held.state)
            .hear_decl_link(|| panic!("CONTROL: no watch is held, so no peer is read"));
        let sink = wz_capi_port::DeclWatchSink::shared(|_: wz_capi_port::DeclWatchEvent<'_>| {});
        held.state
            .decl_watches
            .add(
                &mut *held.state.app,
                wz_capi_port::DeclPlane::Subscribers,
                sink,
            )
            .map_err(|(refused, _)| refused)
            .expect("the session's watches have room for one");
        let read = core::cell::Cell::new(false);
        Dispatch::over(&mut held.state).hear_decl_link(|| {
            read.set(true);
            None
        });
        assert!(
            read.get(),
            "the watch held beside the registry hears the link"
        );
    }

    /// A dispatch hands its planes the delivery it borrows, the one the session's state holds, and
    /// no copy of it: what a plane offers the round goes through the state's own handles. Turned
    /// red by a dispatch that hands `with` a delivery of its own.
    #[test]
    fn a_dispatch_hands_its_planes_the_states_own_delivery() {
        let mut held = held(1);
        put_in(&mut held.state, 0, DIAL_FACE);
        let dial = held.state.faces.held(DIAL_FACE);
        let own = core::ptr::addr_of!(held.state.delivery);
        let mut handed = None;
        let mut hand = Dispatch::over(&mut held.state);
        assert!(
            hand.with_face(dial, false, &mut |_, delivery, _, _, _| {
                handed = Some(core::ptr::eq(&*delivery, own));
            }),
            "CONTROL: the dial role's face is held"
        );
        assert_eq!(handed, Some(true), "the state's own delivery");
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
        put_in(&mut held.state, 0, DIAL_FACE);
        let dial = held.state.faces.held(DIAL_FACE);
        let looked = held.state.delivery.counts.face_lookups;
        assert!(
            Dispatch::over(&mut held.state).with_face(dial, false, &mut |_, _, _, _, _| {}),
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
        let dial = put_in(&mut held.state, 0, DIAL_FACE);
        let five = add_in(&mut held.state, 5).expect("a free place");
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
    /// but the place's told column, or a departed place still found as its face.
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
            links: alloc::vec![LinkSnapshot::unicast("tcp/a:1", "tcp/b:2", None, 512)],
        };
        let (row, _) = FaceLinkRow::of_snapshot(&face, 0).expect("the face's one link");
        let mut held = held(2);
        put_in(&mut held.state, 0, DIAL_FACE);
        let five = add_in(&mut held.state, 5).expect("a free place");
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
            watchers.went(&mut place.told.untold, row);
            place.told.departed = true;
        }
        assert_eq!(told(&held), (true, true), "the departure is the place's");
        assert!(
            held.state.faces.set_mut(five).is_none(),
            "a departed place holds no face"
        );
        let mut walked = 0;
        held.state.faces.each(&mut |_, _| walked += 1);
        assert_eq!(walked, 1, "the dial role's face alone");
    }

    /// A session that dials nothing builds its dial role's face a set of no rows, which takes no span
    /// and nothing of the pools, and the face that comes is lent the first span. The CONTROL is that
    /// face's set, which holds a Final. Turned red by a dial role's set lent rows where its face has
    /// no peer, or by a span index that leaves the first span to it.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn a_session_that_dials_nothing_builds_its_dial_face_a_set_of_no_rows() {
        let pools = PeerPoolRows {
            aliases: 16,
            remote_decls: 16,
            interests: 16,
        };
        let mut held = held_as(1, pools, false);
        assert_eq!(
            held.state.faces.maker().face_places(),
            2,
            "the dial role's place and the face's"
        );
        let mut faces = TestFaces::with_dial(held.state.faces.maker_mut());
        assert!(
            !faces.of(DIAL_FACE).peer.finals.has_room(),
            "the dial role's set has no rows"
        );
        let face = faces
            .add(held.state.faces.maker_mut(), 5)
            .expect("the place kept for it");
        assert_eq!(face.at(), 1);
        let counts = test_peers(1, pools, false).rows.counts();
        if let Some(row) = first_row(faces.of(5), &counts) {
            assert_eq!(
                Some(row),
                held.state.faces.maker().source.span_start(1),
                "the first span"
            );
        }
        holds_one_final(faces.of(5));
        drop(faces);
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
        let mut faces = TestFaces::with_dial(held.state.faces.maker_mut());
        let face = faces
            .add(held.state.faces.maker_mut(), 5)
            .expect("a free place");
        let quota = |set: &FaceRow| set.peer.subscribers.alias_quota().get();
        let one_peer = quota(&*faces.of(5));
        faces.of(5).peer.subscribers.limit_aliases_to(fewer);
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
