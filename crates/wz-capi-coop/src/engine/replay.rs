// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The declarations a link owes its peer, told in turns: the cooperative engine's host of
//! `wz_session_core::replay_cursor::ReplayCursor` (the `declaration-sync-pacing` policy).
//!
//! A link that has just come up has a peer that holds none of what the session declared, so the
//! session declares it again, under the ids it was declared with. The session keeps its
//! declarations in lists by kind, so the sequence the cursor walks is the lists in one fixed order
//! (`ORDER`): the key expressions first, since a subscriber or an Interest may name one, then the
//! subscribers with the liveliness subscribers' Interests (both kinds rows of one table, each told
//! as its row's kind says), the write filters' Interests (a filter's row is its Interest's place,
//! and one that asks nothing holds its place with nothing to send), the queryables and the tokens.
//! The place of an entry is its kind's offset in that order plus
//! its index in the list, so a declaration or a retraction that is made while the replay goes on
//! asks the cursor what to do about the peer, and every list's push and remove goes through it
//! (`announce` and `retract_at`).
//!
//! Without the `declaration-sync-pacing` policy the replay is one turn of the whole sequence, as
//! zenoh-pico's client reopens (`vendor/zenoh-pico/src/net/session.c` @
//! `_z_fut_fn_result_t _z_client_reopen_task_fn(void *ztc_arg, _z_executor_t *executor) {`). With
//! it a turn is a burst of declarations and the next turn is an interval away, which the read's
//! idle wait is shortened to.
//!
//! A build whose domain of the policy leaves `on` out (`ReplayPacing::REACHABLE`) reaches no
//! pace, so it holds that one turn alone, as one lap over the sequence when the link comes up,
//! and nothing of the turns: no cursor moves, no place in the order is read, every face that is
//! up is told a declaration or a retraction as it is made, and no turn is ever due.
//!
//! A refused send is answered by the replay's pace. Without one, it ends the link, as zenoh-pico's
//! reopen task clears a transport it could not send a declaration over and opens again
//! (`vendor/zenoh-pico/src/net/session.c` @ `_z_transport_clear(&s->_tp);`): this engine builds
//! every frame on the heap, so a send is refused only when the link is gone or the declaration
//! cannot be made at all, and neither is a thing a later try on the same link outlives. A paced
//! replay answers a refused turn as its pace says (`ReplayPacing::after_refusal`), as the tokio
//! host does: it tries again from the entry the link refused after the pace's own retry wait, or,
//! with no retry wait or after the no-progress bound, gives the replay up and the link with it
//! ([`TurnEnd::EndsLink`]).
//!
//! The replay a link comes up with ends, when the session and the remote meet as the peer hat's
//! two north-bound peers and the session's config says so (`CoopConfig::initial_interest`), with
//! the `DeclareFinal` of the initial interest: upstream's peer sends it to a new face right after
//! it has propagated what it holds to it
//! (`zenoh/src/net/routing/hat/peer/mod.rs` @ `let do_initial_interest =`), and a zenoh peer's
//! open waits for it. It goes out once, in the turn that tells the last owed declaration, so a
//! paced replay sends it only after its last turn and a replay given up on sends none. The Final
//! answers the Interest the peer hat acts as if the new face had sent, and a build that listens
//! sends it whether or not it answers its peers' Interests (`interest-answer`), as zenoh-pico's
//! peer ends its push to a new peer with it (`vendor/zenoh-pico/src/session/interest.c` @
//! `_Z_RETURN_IF_ERR(_z_interest_send_declare_final(zn, 0, peer));`): a build that does neither,
//! a client that only dials, owes no face the Final, whatever its config says.

use super::link_sets;
use super::CoopLinks;
use super::LinkActions;
use super::{DynSink, SinkOf};
use wz_runtime_coop::faces::{FacePlaces, FaceRecord};
use wz_runtime_coop::ClockSource;
#[cfg(any(wz_interest_answer, feature = "listen"))]
use wz_session_core::extbound::INITIAL_INTEREST_ID;
use wz_session_core::link_life::LinkPhase;
use wz_session_core::link_restriction::{FaceLink, RowLinks};
#[cfg(feature = "group")]
use wz_session_core::locality::Locality;
use wz_session_core::replay_cursor::{Insertion, Removal, ReplayCursor};
use wz_session_core::replay_pacing::{RefusalStep, ReplayPacing};
use wz_session_core::row_callback::ListenerKind;
// The trait of the one send that reads it, the initial interest's Final.
use wz_session_core::named_key::NamedKey;
#[cfg(any(wz_interest_answer, feature = "listen"))]
use wz_session_core::response_sink::DeclareReplySink;
use wz_session_core::session_actions::DeclaredKind;
#[cfg(feature = "liveliness")]
use wz_session_core::session_tables::WireForm;
use wz_session_core::session_tables::{DeclaredRow, DeclaredTable, FilterInterest};
#[cfg(wz_plans)]
use wz_session_core::{named_key::KeyShape, session_tables::InterestKind};

#[cfg(wz_plans)]
use super::plan::{Plan, Span};
use wz_session_core::slot_map::Handle;
use wz_session_core::wire_id::{EntityId, ExprId};

use super::{Core, EngineHalf, Face, FaceRec, SessionState};
use crate::LinkCount;

/// The order the session's tables of declarations are told in. A declaration names what it depends
/// on by a mapping id, and the peer's tables are empty, so what a kind depends on comes before it:
/// the key expressions, then the entities and the Interests, of which none names another. zenoh-pico
/// keeps no order of kinds at all: a reopened session sends its one list of declarations again in
/// the order they were first sent (`vendor/zenoh-pico/src/net/session.c` @
/// `_z_network_message_t *n_msg = _z_network_message_slist_value(iter);`), so an entity may follow
/// an Interest or precede it, and the peer holds the same declarations either way.
const ORDER: &[DeclaredTable] = &[
    DeclaredTable::Keyexprs,
    DeclaredTable::Subscribers,
    DeclaredTable::Interests,
];

/// The table of [`ORDER`] whose slots hold the rows of `table`: the one table of entities for a
/// liveliness subscriber, a token and a queryable, whose rows are that table's, so a row's place is
/// its rank among them.
fn lap_of(table: DeclaredTable) -> DeclaredTable {
    match table {
        DeclaredTable::LivelinessSubscribers
        | DeclaredTable::Tokens
        | DeclaredTable::Queryables => DeclaredTable::Subscribers,
        other => other,
    }
}

/// What a turn of a replay leaves of the link it was told over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TurnEnd {
    /// The link stays; the replay goes on at its next turn, if one is owed.
    Kept,
    /// The replay was given up on a turn the link refused, at once without a pace or when the
    /// pace said so: the link is to end, and the session tells everything again over the next one.
    EndsLink,
}

/// What a declaration sends a link, handed to the walks of the faces by reference: whether the link
/// took it. A trait of one method, so a value handed as `&dyn` has its body made once, where a
/// `dyn Fn`'s table holds `call` and `call_once` apart, each a copy of a small body.
pub(super) trait SendTo<C: ClockSource + 'static, D: ?Sized + DynSink> {
    /// Send it over `actions`: whether the link took it.
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool;

    /// The face at place `at` of the face table was told it, `took` whether its link took it:
    /// `false` too for a leg of a plan written on no link (its face's link went since the
    /// decision). Told once for each face the operation's legs (`Legs::own`) reach, whether sent
    /// now or by the plan's write, so an operation that keeps a column of the faces it asked takes
    /// back each one no link took. Nothing by default.
    fn told(&self, _at: usize, _took: bool) {}
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink, F: Fn(&LinkActions<C, D>) -> bool> SendTo<C, D>
    for F
{
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        self(actions)
    }
}

/// Where the replay of the current link stands; its pace is the session's
/// (`SessionState::replay_pacing`).
pub(super) struct Replay {
    /// How far the peer has been told. Idle while no link is established: a cursor is never
    /// resumed on another link, whose peer holds nothing.
    cursor: ReplayCursor,
    /// Not before this time, in milliseconds on the session's clock, does the next turn send.
    next_turn_ms: u64,
    /// When the replay last told the peer a declaration, or began, in milliseconds on the
    /// session's clock: what a pace's no-progress bound on retrying refused turns counts from.
    last_progress_ms: u64,
    /// When the last turn decided into a plan was decided, while what it told is not yet known to
    /// have reached the link: it counts as progress once the next turn is decided with no refusal
    /// of it between, or once its refused write is found to have told the face something before
    /// the refusal (`Self::refused_at_write`).
    #[cfg(wz_plans)]
    planned_ms: Option<u64>,
    /// Whether the link that came up is still owed the one lap of a build that reaches no pace
    /// (`Core::tell_in_one_lap`): a declaration or a retraction made meanwhile is not told to
    /// it, as the lap reads the tables as they stand when it runs. A build that reaches a pace
    /// keeps the same in its cursor and never sets it.
    lap_owed: bool,
    /// Whether the peer is owed the `DeclareFinal` of the initial interest once it has been told
    /// everything: set when the link comes up, taken by the turn that finishes the replay, and
    /// gone with the link. A replay begun again over the same link (a redeclaration) keeps it.
    #[cfg(any(wz_interest_answer, feature = "listen"))]
    initial_final: bool,
    /// Whether the last turn's send was refused and the replay waits to try it again: what holds
    /// back the declarations still owed over this link (`Self::held_back`).
    #[cfg(all(feature = "link-sets", feature = "liveliness"))]
    held_back: bool,
}

impl Replay {
    /// A replay of a face whose link is not up: nothing is owed.
    pub(super) fn idle() -> Self {
        Self {
            cursor: ReplayCursor::idle(),
            next_turn_ms: 0,
            last_progress_ms: 0,
            #[cfg(wz_plans)]
            planned_ms: None,
            lap_owed: false,
            #[cfg(any(wz_interest_answer, feature = "listen"))]
            initial_final: false,
            #[cfg(all(feature = "link-sets", feature = "liveliness"))]
            held_back: false,
        }
    }

    /// The link has just come up: whether its peer is owed the `DeclareFinal` of the initial
    /// interest after its replay.
    #[cfg(any(wz_interest_answer, feature = "listen"))]
    fn owe_initial_final(&mut self, owed: bool) {
        self.initial_final = owed;
    }

    /// Whether a turn that ended as `end` is the one to send the owed `DeclareFinal` of the
    /// initial interest: one that kept the link and left nothing more owed. Taken once; a turn
    /// that ends the link drops it, the next link being owed its own.
    #[cfg(any(wz_interest_answer, feature = "listen"))]
    fn take_initial_final(&mut self, end: TurnEnd) -> bool {
        let due = match end {
            TurnEnd::Kept => self.initial_final && self.finished(),
            TurnEnd::EndsLink => false,
        };
        if due || end == TurnEnd::EndsLink {
            self.initial_final = false;
        }
        due
    }

    /// Begin, at `now_ms`, to tell a peer that holds nothing the `owed` declarations the session
    /// holds: the first turn is due at once.
    fn begin(&mut self, owed: usize, now_ms: u64) {
        self.cursor = ReplayCursor::begin(owed);
        self.next_turn_ms = now_ms;
        self.last_progress_ms = now_ms;
        #[cfg(all(feature = "link-sets", feature = "liveliness"))]
        {
            self.held_back = false;
        }
        #[cfg(wz_plans)]
        {
            self.planned_ms = None;
        }
    }

    /// Keep what a turn at `now_ms` paced by `pacing` did, `cursor` being where it left the
    /// replay, `told` whether the link took any declaration of it and `refused` whether the link
    /// refused one, and say what the link is left with. An unfinished replay sends its next turn
    /// after the pace's interval, or, when the link refused a send, as the pace's answer to a
    /// refusal says ([`ReplayPacing::after_refusal`]); a session that is not paced gives the
    /// replay up on a refused send, as upstream's one call does (see the module's note). When the
    /// replay is given up, nothing more is owed over this link.
    fn settle(
        &mut self,
        cursor: ReplayCursor,
        told: bool,
        refused: bool,
        now_ms: u64,
        pacing: Option<ReplayPacing>,
    ) -> TurnEnd {
        self.cursor = cursor;
        #[cfg(all(feature = "link-sets", feature = "liveliness"))]
        {
            self.held_back = refused && !cursor.finished();
        }
        if told {
            self.last_progress_ms = now_ms;
        }
        if cursor.finished() {
            return TurnEnd::Kept;
        }
        let wait_ms = if refused {
            let step = match pacing {
                Some(pace) => pace.after_refusal(self.last_progress_ms, now_ms),
                None => RefusalStep::EndsLink,
            };
            match step {
                RefusalStep::RetryIn(wait_ms) => wait_ms,
                RefusalStep::EndsLink => {
                    self.discard();
                    return TurnEnd::EndsLink;
                }
            }
        } else {
            // A turn the link took whole leaves more owed only under a pace, whose interval it
            // waits; an unpaced turn is the whole sequence.
            pacing.map_or(0, |pace| pace.interval_ms())
        };
        self.next_turn_ms = now_ms.saturating_add(wait_ms);
        TurnEnd::Kept
    }

    /// [`Self::settle`] of a turn decided into a plan at `now_ms`, which told the plan
    /// `told` declarations: what the turn told counts as progress only once it is known to have
    /// reached the link (`Self::planned_ms`), and a turn before it whose write was not refused
    /// counts now.
    #[cfg(wz_plans)]
    fn settle_planned(
        &mut self,
        cursor: ReplayCursor,
        told: bool,
        now_ms: u64,
        pacing: Option<ReplayPacing>,
    ) -> TurnEnd {
        if let Some(planned_ms) = self.planned_ms.take() {
            self.last_progress_ms = planned_ms;
        }
        if told {
            self.planned_ms = Some(now_ms);
        }
        self.settle(cursor, false, false, now_ms, pacing)
    }

    /// A write refused the declaration at `place`, decided when the replay stood past it: the
    /// replay goes back to it and its next turn is due as the pace's answer to a refusal says
    /// (`Self::settle`). `told`: whether the write told the face something before the refusal,
    /// which makes the turn it was decided in progress; `owes_final`: whether it left the Final of
    /// the initial interest untold, which the replay owes again.
    #[cfg(wz_plans)]
    fn refused_at_write(
        &mut self,
        place: usize,
        told: bool,
        owes_final: bool,
        now_ms: u64,
        pacing: Option<ReplayPacing>,
    ) -> TurnEnd {
        if let Some(planned_ms) = self.planned_ms.take().filter(|_| told) {
            self.last_progress_ms = planned_ms;
        }
        #[cfg(any(wz_interest_answer, feature = "listen"))]
        if owes_final {
            self.initial_final = true;
        }
        #[cfg(not(any(wz_interest_answer, feature = "listen")))]
        let _ = owes_final;
        let mut cursor = self.cursor;
        cursor.refused(place);
        self.settle(cursor, false, true, now_ms, pacing)
    }

    /// The link is gone: what the peer was told went with it.
    pub(super) fn discard(&mut self) {
        self.cursor = ReplayCursor::idle();
        self.lap_owed = false;
        #[cfg(all(feature = "link-sets", feature = "liveliness"))]
        {
            self.held_back = false;
        }
        #[cfg(wz_plans)]
        {
            self.planned_ms = None;
        }
        #[cfg(any(wz_interest_answer, feature = "listen"))]
        {
            self.initial_final = false;
        }
    }

    /// Whether the peer has been told everything the session owes it: always, in a build that
    /// reaches no pace, whose replay is one lap made when the link comes up.
    pub(super) fn finished(&self) -> bool {
        !ReplayPacing::REACHABLE || self.cursor.finished()
    }

    /// Whether the peer of the link this replay tells, while it is up, was told the declaration at
    /// `place` of the replay's order (`Core::place_of`): once the one lap of a build that reaches no
    /// pace is made, and once the cursor is past the place; a live declaration made behind the
    /// cursor is told at once, and one ahead of it in its turn (`ReplayCursor::inserted`).
    #[cfg(all(feature = "link-sets", feature = "liveliness"))]
    pub(super) fn has_told(&self, place: usize) -> bool {
        !self.lap_owed && (self.cursor.finished() || place < self.cursor.next())
    }

    /// Whether what is still owed over this link waits on a turn the link refused, which the
    /// pace tries again: no longer once a turn is taken or the link is gone.
    #[cfg(all(feature = "link-sets", feature = "liveliness"))]
    pub(super) fn held_back(&self) -> bool {
        self.held_back
    }

    /// When the next turn is due, while a replay is owed: never, in a build that reaches no pace.
    pub(super) fn next_turn_ms(&self) -> Option<u64> {
        (ReplayPacing::REACHABLE && !self.cursor.finished()).then_some(self.next_turn_ms)
    }

    /// Whether a turn is owed and due at `now_ms` (`Self::next_turn_ms`): never, in a build that
    /// reaches no pace. Asked by the read that steps each face itself (`direct`), which a build
    /// that keeps the round has not.
    #[cfg(any(test, not(wz_round)))]
    pub(super) fn turn_due(&self, now_ms: u64) -> bool {
        self.next_turn_ms().is_some_and(|due_ms| now_ms >= due_ms)
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> Core<L, C> {
    /// The place of the declaration at `rank` of `table`'s slot order in the replay's order.
    /// Only a replay's cursor reads a place, so a build that reaches no pace reads none.
    pub(super) fn place(&self, table: DeclaredTable, rank: usize) -> usize {
        if !ReplayPacing::REACHABLE {
            return 0;
        }
        held_before(super::tables(&self.session.app), Some(lap_of(table))).saturating_add(rank)
    }

    /// The place in the replay's order of the declaration `declared` names, the one past the last
    /// of its table for a row that names none: its rank in its table's slot order, which the
    /// replay tells them in.
    // Out of line: every kind's declaration, and the retraction of a key expression, read it.
    #[inline(never)]
    pub(super) fn place_of(&self, declared: DeclaredRow) -> usize {
        if !ReplayPacing::REACHABLE {
            return 0;
        }
        let tables = super::tables(&self.session.app);
        let slots = tables.slots_of(declared.table);
        let rank = slots.rank_of(declared.row).unwrap_or(slots.len());
        held_before(tables, Some(lap_of(declared.table))).saturating_add(rank)
    }

    /// The place in the replay's order of the declaration `declared` names while its table holds it:
    /// `None` for a row that went, which a replay tells no more.
    #[cfg(wz_plans)]
    pub(super) fn held_place(&self, declared: DeclaredRow) -> Option<usize> {
        let tables = super::tables(&self.session.app);
        let rank = tables.slots_of(declared.table).rank_of(declared.row)?;
        Some(held_before(tables, Some(lap_of(declared.table))).saturating_add(rank))
    }

    /// A write to the face at `at` refused the declaration at `place` (`Replay::refused_at_write`):
    /// what it leaves of the link. A build that reaches no pace forgets a refused live
    /// declaration, as it always has: its replay is one lap, told under the face's own place and
    /// not from a plan.
    #[cfg(wz_plans)]
    pub(super) fn refused_at_write(
        &mut self,
        at: usize,
        place: usize,
        told: bool,
        owes_final: bool,
        now_ms: u64,
    ) -> TurnEnd {
        if !ReplayPacing::REACHABLE {
            return TurnEnd::Kept;
        }
        let pacing = self.session.replay_pacing;
        self.engine
            .transport
            .links
            .face_mut(&mut self.session.faces, at)
            .map_or(TurnEnd::Kept, |face| {
                face.replay
                    .refused_at_write(place, told, owes_final, now_ms, pacing)
            })
    }

    /// Tell each face that is up of the declaration `declared` names, from its row, unless it is
    /// not to be told now, through `legs`: the tables stored it before any face is told of it,
    /// and whatever the session's state refuses was refused before this. It is not told to a face
    /// that is not up, which declares it when it comes up, nor where that face's replay has not
    /// reached its place, which sends it in its turn. A face that refuses it, or that a plan with
    /// no room left tells nothing, has its replay put back to its place, so the face is told it,
    /// and what follows it, by its next turn: each face is its own failure domain, and nothing is
    /// undone on one face for another's refusal. A group's row is told it from the same row, as
    /// the group's declarations tell it (`tell_group`): the one fan-out of a declaration over
    /// every row, to the groups whose slots the entity's links name. Call it once for each
    /// declaration.
    // Out of line: every kind's declaration announces through it, and the message of each kind
    // is built in `told` alone.
    #[inline(never)]
    pub(super) fn announce(&mut self, declared: DeclaredRow, legs: &mut Legs<'_, C, L>) {
        let place = self.place_of(declared);
        let app = &self.session.app;
        // An entity declared on a set is told to the faces its links admit alone.
        let links = super::tables(app).links_of(declared);
        announce_on(
            self.engine
                .transport
                .links
                .places_mut(&mut self.session.faces),
            place,
            declared,
            // A row whose key the tables name no more has nothing a face could be told now.
            declared_value(super::tables(app), declared)
                .filter(|value| !matches!(value, Declared::Unnamed)),
            links,
            legs,
        );
        #[cfg(feature = "group")]
        {
            let tables = super::tables(app);
            let groups = self.engine.groups.joins();
            for group in groups.filter(|group| link_sets::reaches_group(links, group.row())) {
                super::through_group::<L, C>(group, legs.tx(), |push| {
                    tell_group(tables, group, push, declared);
                });
            }
        }
    }

    /// Tell the peer of each face that is up, that the links of the declaration `declared` names
    /// admit and whose replay is past it, the declaration again, through `legs`: how many links
    /// took it. A face whose replay has not reached it is told it by the replay, and not counted;
    /// no replay moves, the declaration standing where it stood. Refused for a row that no longer
    /// stands.
    pub(super) fn reannounce(
        &mut self,
        declared: DeclaredRow,
        legs: &mut Legs<'_, C, L>,
    ) -> Result<usize, wz_capi_port::RedeclareRefusal> {
        if super::tables(&self.session.app)
            .entity_of(declared)
            .is_none()
        {
            return Err(wz_capi_port::RedeclareRefusal::Undeclared);
        }
        let place = self.place_of(declared);
        let tables = super::tables(&self.session.app);
        let links = tables.links_of(declared);
        let Some(value) =
            declared_value(tables, declared).filter(|value| !matches!(value, Declared::Unnamed))
        else {
            return Ok(0);
        };
        let faces = self
            .engine
            .transport
            .links
            .places_mut(&mut self.session.faces);
        let mut entry = None;
        Ok(faces
            .placed()
            .filter(|(at, held)| {
                held.face.up(held.row).is_some_and(|wire| {
                    emits_now(held.face, held.row, place, links)
                        && legs.tell(*at, wire, Some(declared), value, &mut entry) == Some(true)
                })
            })
            .count())
    }

    /// The write filter whose place among the Interests was `rank`, read while it stood, went,
    /// with `interest`, the Interest it held last, told through the faces `links` (its set, read
    /// while it stood) admits: tell each face whose peer was asked it its Final, and move every
    /// face's replay past the place ([`Self::retract_at`]), which a filter that asked nothing held
    /// too. Nothing when `rank` is `None`.
    // Out of line: the filter's and the listener's undeclarations end their Interest alike.
    #[inline(never)]
    pub(super) fn end_interest(
        &mut self,
        interest: Option<EntityId>,
        rank: Option<usize>,
        links: RowLinks,
        legs: &mut Legs<'_, C, L>,
    ) {
        if let Some(at) = rank {
            let place = self.place(DeclaredTable::Interests, at);
            let retract = interest.map(|interest| Retract::Interest(u64::from(interest)));
            self.retract_at(place, retract, links, legs);
        }
    }

    /// The declaration that lay at `place` in the replay's order was removed: tell `retract`,
    /// when there is one, to each face that is up, that `links` (the declaration's, read while it
    /// stood) admits and whose peer was told of it, through `legs`, and move every face's replay
    /// past it. Call it once, after the row went, with the place read while it stood: a send then
    /// finds none of the session's tables borrowed. A retraction is told as it is made or not at
    /// all, as a replay tells only declarations that stand.
    #[inline(never)]
    pub(super) fn retract_at(
        &mut self,
        place: usize,
        retract: Option<Retract<'_>>,
        links: RowLinks,
        legs: &mut Legs<'_, C, L>,
    ) {
        // A group's row is told it as the group was told what went (`Retract::tell_group`), if
        // the declaration's links reach the group.
        #[cfg(feature = "group")]
        if let Some(retract) = retract {
            let groups = self.engine.groups.joins();
            for group in groups.filter(|group| link_sets::reaches_group(links, group.row())) {
                super::through_group::<L, C>(group, legs.tx(), |push| {
                    retract.tell_group(group, push);
                });
            }
        }
        let faces = self
            .engine
            .transport
            .links
            .places_mut(&mut self.session.faces);
        // The retraction's entry in the plan, made once for every face it is told to.
        let mut entry = None;
        for (at, held) in faces.placed_mut() {
            if held.row.life.phase() != LinkPhase::Up {
                continue;
            }
            // The wire and the replay are fields apart: the replay's cursor moves while the wire
            // is held.
            let face = held.face;
            let Some(wire) = face.link.wire() else {
                continue;
            };
            // A build that reaches no pace told the peer everything with the lap its link came up
            // with, once that lap ran.
            let told = if ReplayPacing::REACHABLE {
                matches!(face.replay.cursor.removed(place), Removal::Retract)
            } else {
                !face.replay.lap_owed
            };
            // A face the declaration's links did not admit was never told it.
            let admitted = links.admits(link_sets::face_link(&*held.row));
            if let Some(retract) = retract.filter(|_| told && admitted) {
                legs.retract(at, wire, retract, &mut entry);
            }
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static> EngineHalf<L, C> {
    /// How many declarations the session holds, which is how many a replay owes.
    fn sequence_len(&self, session: &SessionState<FaceRec<C, L>>) -> usize {
        held_before(super::tables(&session.app), None)
    }

    /// Tell the peer of the face at `at` of the declaration at `place` through `legs`, read off
    /// its row as it is told: whether the link took it, a place with nothing to send counting as
    /// taken. `None` while the face holds no link, or the plan has no room left for it.
    fn emit(
        &self,
        session: &SessionState<FaceRec<C, L>>,
        at: usize,
        place: usize,
        legs: &mut Legs<'_, C, L>,
    ) -> Option<bool> {
        let wire = session.faces.face(at)?.link.wire()?;
        let tables = super::tables(&session.app);
        // A declaration whose links do not admit the face is not told to it, which counts as
        // taken: its retraction is not told to it either (`Self::retract_at`).
        let link = session
            .faces
            .get(at)
            .map_or(FaceLink::UNNAMED, |held| link_sets::face_link(&held.row));
        let Some(declared) =
            declared_at(tables, place).filter(|declared| tables.links_of(*declared).admits(link))
        else {
            return Some(true);
        };
        match declared_value(tables, declared) {
            Some(value) => legs.tell(at, wire, Some(declared), value, &mut None),
            None => Some(true),
        }
    }

    /// The link of the face at `at` has been established: begin to tell its peer what the session
    /// holds, and send the first turn of it through `legs`; what that turn leaves of the link. In
    /// a build that reaches no pace the first turn is the whole of it ([`Self::tell_in_one_lap`]).
    /// A build that writes plans begins the replay under the lock and makes the turn apart
    /// (`CoopEngine::replay_face`).
    /// Out of line: a link brought up and a redeclare each begin a replay.
    #[cfg(not(wz_plans))]
    #[inline(never)]
    pub(super) fn begin_replay(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        at: usize,
        now_ms: u64,
        legs: &mut Legs<'_, C, L>,
    ) -> TurnEnd {
        if !ReplayPacing::REACHABLE {
            return self.tell_in_one_lap(session, at, legs);
        }
        self.start_replay(session, at, now_ms);
        self.replay_turn(session, at, now_ms, legs)
    }

    /// Set the replay of the face at `at` to tell its peer, from `now_ms` on, everything the
    /// session holds, its first turn due at once. A build that reaches no pace, whose replay is
    /// one lap and keeps no cursor, marks the lap owed: what is declared or retracted before it
    /// runs is the lap's to tell, not the operation's.
    pub(super) fn start_replay(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        at: usize,
        now_ms: u64,
    ) {
        if !ReplayPacing::REACHABLE {
            if let Some(face) = self.transport.links.face_mut(&mut session.faces, at) {
                face.replay.lap_owed = true;
            }
            return;
        }
        let owed = self.sequence_len(session);
        if let Some(face) = self.transport.links.face_mut(&mut session.faces, at) {
            face.replay.begin(owed, now_ms);
        }
    }

    /// Tell the peer of the face at `at` every declaration the session holds, in the replay's
    /// order, in one lap through the link's wire `tx`, as upstream's reopen sends its whole cache
    /// of declarations (see the module's note): what the lap leaves of the link,
    /// [`TurnEnd::EndsLink`] at the first send the link refuses, as the reopen clears a transport
    /// it could not send one over. The replay of a build that reaches no pace, which keeps no
    /// cursor: the lap ends before the session does anything else, so nothing is owed past it. A
    /// lap with no wire to tell it through stops at its first place.
    /// The lap is ended by the `DeclareFinal` of the initial interest when its link owes one
    /// ([`Self::end_initial_interest`]).
    pub(super) fn tell_in_one_lap(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        at: usize,
        legs: &mut Legs<'_, C, L>,
    ) -> TurnEnd {
        if let Some(face) = self.transport.links.face_mut(&mut session.faces, at) {
            face.replay.lap_owed = false;
        }
        let end = self.tell_lap(session, at, legs);
        self.end_initial_interest(session, at, end, legs)
    }

    /// [`Self::tell_in_one_lap`] without the Final: the declarations of the lap.
    fn tell_lap(
        &self,
        session: &SessionState<FaceRec<C, L>>,
        at: usize,
        legs: &mut Legs<'_, C, L>,
    ) -> TurnEnd {
        for place in 0..self.sequence_len(session) {
            match self.emit(session, at, place, legs) {
                Some(true) => {}
                Some(false) => return TurnEnd::EndsLink,
                None => break,
            }
        }
        TurnEnd::Kept
    }

    /// The link of the face at `at` has just come up, its peer met as `peer_hat` says
    /// (`SessionLinkActions::meets_remote_as_peer_hat`, read off the link as it came up): owe
    /// its peer the `DeclareFinal` of the initial interest once the replay has told it
    /// everything when the session's config ends a push so and the two meet as the peer hat's
    /// two north-bound peers. A client, a router and a remote whose role never arrived are owed
    /// none.
    #[cfg(any(wz_interest_answer, feature = "listen"))]
    pub(super) fn owe_link_initial_final(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        at: usize,
        peer_hat: Option<bool>,
    ) {
        let owed = self.config.initial_interest && peer_hat == Some(true);
        if let Some(face) = self.transport.links.face_mut(&mut session.faces, at) {
            face.replay.owe_initial_final(owed);
        }
    }

    /// Send the face at `at` the `DeclareFinal` of the initial interest through the link's wire
    /// `tx` when the turn that ended as `end` told its peer the last of what it was owed and the
    /// Final is owed ([`Replay::take_initial_final`]), after every declaration of the replay, as
    /// upstream's peer ends what it propagates to a new face with it. What the turn leaves of the
    /// link, as it left it. The Final is written as an answer to an interest is, from its parts
    /// into the slot the link lends where the build lends one, so a session with no heap frame
    /// sends it too. A Final with no wire to go through stays owed.
    #[cfg(any(wz_interest_answer, feature = "listen"))]
    fn end_initial_interest(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        at: usize,
        end: TurnEnd,
        legs: &mut Legs<'_, C, L>,
    ) -> TurnEnd {
        let due = self
            .transport
            .links
            .face_mut(&mut session.faces, at)
            .is_some_and(|face| face.replay.take_initial_final(end));
        if !due {
            return end;
        }
        let sent = session
            .faces
            .face(at)
            .and_then(|face| face.link.wire())
            .and_then(|wire| legs.initial_final(at, wire));
        if sent.is_none() {
            if let Some(face) = self.transport.links.face_mut(&mut session.faces, at) {
                face.replay.owe_initial_final(true);
            }
        }
        end
    }

    /// The end of a turn in a build that neither listens nor answers an Interest, whose links are
    /// owed no Final: what the turn leaves of the link, as it left it.
    #[cfg(not(any(wz_interest_answer, feature = "listen")))]
    fn end_initial_interest(
        &self,
        _session: &SessionState<FaceRec<C, L>>,
        _at: usize,
        end: TurnEnd,
        _legs: &mut Legs<'_, C, L>,
    ) -> TurnEnd {
        end
    }

    /// One turn of the replay of the face at `at` through the link's wire `tx`, if one is owed
    /// and due: the burst of the pace, or everything when the session is not paced, from the
    /// entry the last turn stopped at, ended by the `DeclareFinal` of the initial interest when
    /// it is the turn that finishes a replay that owes one ([`Self::end_initial_interest`]).
    /// What the turn leaves of the link: [`TurnEnd::EndsLink`] when the replay was given up on a
    /// refused send, which the caller answers by ending the link.
    pub(super) fn replay_turn(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        at: usize,
        now_ms: u64,
        legs: &mut Legs<'_, C, L>,
    ) -> TurnEnd {
        let end = self.tell_turn(session, at, now_ms, legs);
        self.end_initial_interest(session, at, end, legs)
    }

    /// [`Self::replay_turn`] without the Final: the declarations of one turn.
    fn tell_turn(
        &mut self,
        session: &mut SessionState<FaceRec<C, L>>,
        at: usize,
        now_ms: u64,
        legs: &mut Legs<'_, C, L>,
    ) -> TurnEnd {
        // A place with no face has no replay to send.
        let Some(Face { replay, .. }) = session.faces.face(at) else {
            return TurnEnd::Kept;
        };
        if replay.cursor.finished() || now_ms < replay.next_turn_ms {
            return TurnEnd::Kept;
        }
        let pacing = session.replay_pacing;
        let burst = pacing.map_or(usize::MAX, |pace| pace.burst());
        // A plan holds part of a burst past its room, with the Final that may end it; the rest is
        // the next part of the turn, due at once.
        let part = burst.min(legs.turn_room());
        let mut cursor = replay.cursor;
        let mut told = false;
        let mut refused = false;
        for place in cursor.turn(part) {
            match self.emit(session, at, place, legs) {
                Some(true) => told = true,
                Some(false) => {
                    cursor.refused(place);
                    refused = true;
                    break;
                }
                // No wire to tell it through, or no room left in the plan: the turn stops at the
                // declaration, which is no refusal, and the next turn tells the rest.
                None => {
                    cursor.refused(place);
                    break;
                }
            }
        }
        let cut = !refused && (part < burst || legs.is_short());
        // A turn written from a plan is known to have reached the link only at its write.
        #[cfg(wz_plans)]
        let planned = !legs.sends_now() && !refused;
        self.transport
            .links
            .face_mut(&mut session.faces, at)
            .map_or(TurnEnd::Kept, |face| {
                #[cfg(wz_plans)]
                let end = if planned {
                    face.replay.settle_planned(cursor, told, now_ms, pacing)
                } else {
                    face.replay.settle(cursor, told, refused, now_ms, pacing)
                };
                #[cfg(not(wz_plans))]
                let end = face.replay.settle(cursor, told, refused, now_ms, pacing);
                if cut {
                    face.replay.next_turn_ms = now_ms;
                }
                end
            })
    }
}

/// The declaration at `place` in the replay's order of `tables`; `None` for a place with nothing
/// to send.
fn declared_at(tables: &super::CoopTables, place: usize) -> Option<DeclaredRow> {
    let mut left = place;
    for &table in ORDER {
        let slots = tables.slots_of(table);
        let Some(rest) = left.checked_sub(slots.len()) else {
            return slots.nth_live(left).map(|row| DeclaredRow { table, row });
        };
        left = rest;
    }
    // A place past the sequence is a defect of the cursor and has nothing to send.
    None
}

/// How many declarations the session holds in the tables before `end` in the replay's order, or
/// in every table when `end` is `None`: the place of `end`'s first declaration, or the length
/// of the sequence. The counts are of declarations the session holds in memory, so no sum of them
/// reaches `usize::MAX`; were one to, it would saturate to a place past the sequence, which has
/// nothing to send.
fn held_before(tables: &super::CoopTables, end: Option<DeclaredTable>) -> usize {
    ORDER
        .iter()
        .take_while(|&&table| Some(table) != end)
        .map(|&table| tables.slots_of(table).len())
        .fold(0, usize::saturating_add)
}

/// Tell `face` of the declaration `declared` names, read from its row in `tables`: whether the
/// face took it, `None` when `declared` names no row. A key the tables name no more is refused.
/// The row is read by one body for every face ([`declared_value`]); only the send is the face's.
#[cfg(feature = "group")]
fn told<T: Tell + ?Sized>(
    tables: &super::CoopTables,
    face: &T,
    declared: DeclaredRow,
) -> Option<bool> {
    Some(tell_value(face, declared_value(tables, declared)?))
}

/// Tell `face` of `value`, a declaration as its row reads: whether the face took it. One body for
/// every kind, which reads the kind, so a turn of the replay, a declaration announced to the faces
/// and the groups, and a plan's leg build each kind's message here alone.
fn tell_value<T: Tell + ?Sized>(face: &T, value: Declared<'_>) -> bool {
    match value {
        Declared::Keyexpr(id, key) => face.keyexpr(id, key),
        Declared::Interest(interest) => face.interest(interest),
        Declared::Entity(entity) => face.entity(entity),
        #[cfg(feature = "liveliness")]
        Declared::Ask {
            id,
            key,
            form,
            history,
        } => face.ask(id, key, form, history),
        Declared::Unnamed => false,
    }
}

/// Where a declaration read off its row is told ([`tell_value`]): a link's actions, which send it to
/// the link's peer, or a group's push, which tells the group as the group's declarations say. The
/// value each is handed is the one [`declared_value`] reads, so what a link is told and what a
/// group is told of one row cannot differ but by what the face makes of it. Each answers whether
/// it took what it was handed.
pub(super) trait Tell {
    /// The key expression `key` declared as `id`.
    fn keyexpr(&self, id: ExprId, key: &str) -> bool;

    /// A write filter's Interest.
    fn interest(&self, interest: FilterInterest<'_>) -> bool;

    /// A subscriber, a queryable or a token.
    fn entity(&self, entity: ToldEntity<'_>) -> bool;

    /// A liveliness subscriber's Interest, with the tokens alive now when `history`.
    #[cfg(feature = "liveliness")]
    fn ask(&self, id: EntityId, key: &str, form: WireForm<'_>, history: bool) -> bool;
}

/// A link is told each kind by the send of its kind, naming a key as its key-wire form does
/// ([`super::key_on_link`]).
impl<C: ClockSource + 'static, D: ?Sized + DynSink> Tell for LinkActions<C, D> {
    fn keyexpr(&self, id: ExprId, key: &str) -> bool {
        self.send_declare_keyexpr(id, key).is_ok()
    }

    fn interest(&self, interest: FilterInterest<'_>) -> bool {
        super::send_interest(interest, self)
    }

    fn entity(&self, entity: ToldEntity<'_>) -> bool {
        self.send_declare_entity(
            entity.kind,
            entity.id,
            super::key_on_link(self, entity.key),
            entity.complete,
        )
        .is_ok()
    }

    #[cfg(feature = "liveliness")]
    fn ask(&self, id: EntityId, key: &str, form: WireForm<'_>, history: bool) -> bool {
        super::liveliness::ask(self, id, key, form, history)
    }
}

/// An entity of the session's as a face is told it, read off its row: its kind, its id, its key as
/// the session names it, whether a queryable answers for the whole of its key, and, for a group,
/// the origin of the traffic it takes, as no group is told an entity of the session alone (a link
/// is told it whatever its origin).
#[derive(Clone, Copy)]
pub(super) struct ToldEntity<'t> {
    pub(super) kind: DeclaredKind,
    pub(super) id: EntityId,
    pub(super) key: NamedKey<'t>,
    pub(super) complete: bool,
    #[cfg(feature = "group")]
    pub(super) origin: Locality,
}

/// A declaration of the session as a link is told it, read off its row: what the send of its kind
/// writes, borrowed from the tables while a turn holds them, or from the plan that copied it.
#[derive(Clone, Copy)]
pub(super) enum Declared<'t> {
    /// A key expression declared as this mapping id.
    Keyexpr(ExprId, &'t str),
    /// A write filter's Interest.
    Interest(FilterInterest<'t>),
    /// A subscriber, a queryable or a token, its kind as data.
    Entity(ToldEntity<'t>),
    /// A liveliness subscriber's Interest, with the tokens alive now when `history`.
    #[cfg(feature = "liveliness")]
    Ask {
        id: EntityId,
        key: &'t str,
        form: WireForm<'t>,
        history: bool,
    },
    /// An entity whose key the tables name no more: refused.
    Unnamed,
}

/// The declaration `declared` names, read off its row in `tables`: `None` for a row that names
/// none. Generic over nothing, so a build that sends through several links' actions reads the row
/// by one body whichever it sends through; a build of one link's has one caller, which it is left
/// to the compiler to inline, as a body kept apart for one caller is a call and a returned value
/// more and no copy fewer.
fn declared_value(tables: &super::CoopTables, declared: DeclaredRow) -> Option<Declared<'_>> {
    let bits = declared.row;
    match declared.table {
        DeclaredTable::Keyexprs => {
            let row = tables.keyexprs().get(Handle::from_bits(bits)?)?;
            Some(Declared::Keyexpr(row.id(), row.key()))
        }
        // One table holds every kind of entity, whichever of their names the word gives: the row's
        // kind is read off the row. A liveliness subscriber's row is told as its Interest, with
        // the tokens alive now when it asked for them.
        DeclaredTable::Subscribers
        | DeclaredTable::LivelinessSubscribers
        | DeclaredTable::Tokens
        | DeclaredTable::Queryables => {
            let row = tables.subscribers().get(Handle::from_bits(bits)?)?;
            let kind = match row.callback().kind() {
                ListenerKind::Samples => DeclaredKind::Subscriber,
                #[cfg(feature = "liveliness")]
                ListenerKind::Token => DeclaredKind::Token,
                #[cfg(feature = "liveliness")]
                ListenerKind::Tokens => {
                    let row = row.liveliness()?;
                    return Some(Declared::Ask {
                        id: row.id(),
                        key: row.key().as_str(),
                        form: tables.wire_of(row.key()),
                        history: row.history(),
                    });
                }
                #[cfg(feature = "queryable")]
                ListenerKind::Queries => DeclaredKind::Queryable,
                // A kind the build keeps no row of.
                #[cfg(not(feature = "liveliness"))]
                ListenerKind::Tokens | ListenerKind::Token => return None,
                #[cfg(not(feature = "queryable"))]
                ListenerKind::Queries => return None,
            };
            Some(match tables.named(row.key()) {
                Some(key) => Declared::Entity(ToldEntity {
                    kind,
                    id: row.id(),
                    key,
                    complete: row.complete(),
                    #[cfg(feature = "group")]
                    origin: row.origin(),
                }),
                None => Declared::Unnamed,
            })
        }
        // A write filter is told as the Interest it holds; one that holds none has nothing to send.
        DeclaredTable::Interests => {
            let row = tables.write_filters().get(Handle::from_bits(bits)?)?;
            Some(Declared::Interest(row.interest()?))
        }
    }
}

/// The kind of entity the rows of `table` hold, as the session's one send of an entity's
/// declaration and retraction names it: `None` for a table whose rows are not entities a link
/// is told by kind (the key expressions, the write filters' and the liveliness subscribers'
/// Interests) and for one the build keeps no rows of.
pub(super) fn entity_kind(table: DeclaredTable) -> Option<DeclaredKind> {
    match table {
        DeclaredTable::Subscribers => Some(DeclaredKind::Subscriber),
        #[cfg(feature = "queryable")]
        DeclaredTable::Queryables => Some(DeclaredKind::Queryable),
        #[cfg(feature = "liveliness")]
        DeclaredTable::Tokens => Some(DeclaredKind::Token),
        _ => None,
    }
}

/// A retraction as a link is told it: the id of what went and, for an entity whose declaration
/// asked to be retracted by its key, the declaration and the rest of the key it names, read before
/// its row went. It borrows nothing of the session's tables, so it is told once the rows went,
/// over a link lent apart from the session's state ([`tell_on`]).
#[derive(Clone, Copy)]
pub(super) enum Retract<'a> {
    /// The key expression declaration of this mapping id.
    Keyexpr(ExprId),
    /// The Interest of this id ends.
    Interest(u64),
    /// A subscriber, a queryable or a token, its kind as data.
    Entity {
        kind: DeclaredKind,
        id: EntityId,
        names: Option<(ExprId, &'a str)>,
    },
}

impl Retract<'_> {
    /// Tell it over `actions`.
    // Out of line: a retraction and an announce undone each tell one, and every kind's message is
    // built by the session's one send of an entity's retraction.
    #[inline(never)]
    fn tell<C: ClockSource + 'static, D: ?Sized + DynSink>(self, actions: &LinkActions<C, D>) {
        match self {
            Self::Keyexpr(id) => actions.send_undeclare_kexpr(id),
            Self::Interest(id) => actions.send_interest_final(id),
            Self::Entity { kind, id, names } => {
                actions.send_undeclare_entity(kind, u64::from(id), names)
            }
        }
    }

    /// Tell it to `group`: a key expression's retraction. An entity's is told the groups from its
    /// row before the row goes (`retract_from_group`), an Interest's Final is told no group, and a
    /// liveliness subscriber's ask of the groups is ended apart.
    #[cfg(feature = "group")]
    fn tell_group<K, C, G, P>(self, group: &super::group::GroupFace<K, C, G>, push: &P)
    where
        P: super::group::GroupPush + ?Sized,
        K: ?Sized + DynSink,
        C: ClockSource + 'static,
        G: wz_runtime_coop::group_transport::SplitGroup + 'static,
    {
        if let Self::Keyexpr(id) = self {
            group.retract_keyexpr(push, id);
        }
    }
}

/// A group a declaration is told to, through `push`, as the group's declarations tell it
/// ([`Tell`]): a key expression's declaration and an entity's announcement. An Interest is told no
/// group (a write filter asks the groups apart, `GroupFace::ask_filter`), nor is a liveliness
/// subscriber's (it asks them apart, `GroupFace::ask_liveliness`): each counts as taken.
#[cfg(feature = "group")]
struct GroupTell<'g, K, C, G, P>
where
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: wz_runtime_coop::group_transport::SplitGroup + 'static,
    P: ?Sized,
{
    group: &'g super::group::GroupFace<K, C, G>,
    push: &'g P,
}

#[cfg(feature = "group")]
impl<K, C, G, P> Tell for GroupTell<'_, K, C, G, P>
where
    P: super::group::GroupPush + ?Sized,
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: wz_runtime_coop::group_transport::SplitGroup + 'static,
{
    fn keyexpr(&self, id: ExprId, key: &str) -> bool {
        self.group.announce_keyexpr(self.push, id, key);
        true
    }

    fn interest(&self, _interest: FilterInterest<'_>) -> bool {
        true
    }

    fn entity(&self, entity: ToldEntity<'_>) -> bool {
        self.group.announce(self.push, entity);
        true
    }

    #[cfg(feature = "liveliness")]
    fn ask(&self, _id: EntityId, _key: &str, _form: WireForm<'_>, _history: bool) -> bool {
        true
    }
}

/// Tell `group` of the declaration `declared` names, read off its row in `tables` by the body
/// that reads it for a link ([`told`]).
#[cfg(feature = "group")]
// Out of line: each declaration a group is told inlined the read of its row.
#[inline(never)]
fn tell_group<K, C, G, P>(
    tables: &super::CoopTables,
    group: &super::group::GroupFace<K, C, G>,
    push: &P,
    declared: DeclaredRow,
) where
    P: super::group::GroupPush + ?Sized,
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: wz_runtime_coop::group_transport::SplitGroup + 'static,
{
    let _ = told(tables, &GroupTell { group, push }, declared);
}

/// Tell `group` the retraction of the entity `declared` names, read off its row in `tables`
/// before the row goes, as a link is told it: the entity as it was announced ([`declared_value`])
/// and the key a link's retraction names, read off the row as the undeclaration reads it
/// (`Retracting::names`). The group keeps no list of what it was told, so it is read here. A row
/// of no entity (a key expression's, a liveliness subscriber's) tells it nothing.
#[cfg(feature = "group")]
pub(super) fn retract_from_group<K, C, G, P>(
    tables: &super::CoopTables,
    group: &super::group::GroupFace<K, C, G>,
    push: &P,
    declared: DeclaredRow,
) where
    P: super::group::GroupPush + ?Sized,
    K: ?Sized + DynSink,
    C: ClockSource + 'static,
    G: wz_runtime_coop::group_transport::SplitGroup + 'static,
{
    let Some(Declared::Entity(entity)) = declared_value(tables, declared) else {
        return;
    };
    let retraction = tables
        .declaration_of(declared)
        .and_then(|declaration| tables.retraction_of(declaration.key));
    let names = retraction.map(|retraction| retraction.names(entity.key.text()));
    group.retract(push, entity, names);
}

/// [`Core::announce`] over `faces` alone, the declaration `declared` at `place` in the
/// replay's order told as `value`, read off its row (`None` for a row that names nothing to
/// send). One body for every kind of declaration.
///
/// Each face that is up is offered the declaration where its replay stands, and every face's
/// replay moves past it as it takes its place. A face whose replay is past it is told it now; one
/// that refuses it, or that the plan has no room to tell, has its replay put back to the place.
#[inline(never)]
fn announce_on<C: ClockSource + 'static, L: CoopLinks + 'static>(
    faces: &mut impl FacePlaces<Face<C, L>, LinkCount>,
    place: usize,
    declared: DeclaredRow,
    value: Option<Declared<'_>>,
    links: RowLinks,
    legs: &mut Legs<'_, C, L>,
) {
    // Whether the replay of `face` is past the declaration, so its link is told it now: in a
    // build that reaches no pace, once the lap its link came up with ran. A face the
    // declaration's links do not admit is told nothing of it, now or in its replay.
    let emits_now = |face: &Face<C, L>, row: &super::registry::RowHold| {
        if !links.admits(link_sets::face_link(row)) {
            return false;
        }
        if !ReplayPacing::REACHABLE {
            return !face.replay.lap_owed;
        }
        let mut cursor = face.replay.cursor;
        cursor.inserted(place) == Insertion::EmitNow
    };
    // The declaration's entry in the plan, made once for every face it is told to.
    let mut entry = None;
    for (at, held) in faces.placed_mut() {
        let face = &*held.face;
        let row = &*held.row;
        let Some(wire) = face.up(row) else {
            continue;
        };
        let told = match value.filter(|_| emits_now(face, row)) {
            Some(value) => legs.tell(at, wire, Some(declared), value, &mut entry),
            // Told by its replay in its turn, or a row with nothing to send.
            None => Some(true),
        };
        if ReplayPacing::REACHABLE {
            let cursor = &mut held.face.replay.cursor;
            let _ = cursor.inserted(place);
            if told != Some(true) {
                cursor.refused(place);
            }
        }
    }
}

/// Where the entry of one message stands in a plan as its faces are told it ([`Legs`]): not made
/// yet, made at its index, or found no room for.
type EntryAt = Option<Option<usize>>;

/// What a decision tells the faces through ([`Core::announce`], [`Core::retract_at`], a turn of a
/// replay): where the build writes plans (`wz_plans`) and the caller holds a slot, the plan of
/// that slot, written to each face after the session's lock; otherwise each face's link, sent now
/// through `tx`, the hold the caller took. `tx` is also what a group's row is reached through.
pub(super) struct Legs<'a, C: ClockSource + 'static, L: CoopLinks + 'static> {
    tx: super::LinkTxOf<'a, C, L>,
    #[cfg(wz_plans)]
    draft: Option<super::plan::Draft<'a>>,
    /// The operation's own message (`Self::own`), as its caller made it.
    own: Option<&'a dyn SendTo<C, SinkOf<L>>>,
}

impl<'a, C: ClockSource + 'static, L: CoopLinks + 'static> Legs<'a, C, L> {
    /// Sends made now, through `tx`, the operation's own message being `own`.
    pub(super) fn now(
        tx: super::LinkTxOf<'a, C, L>,
        own: Option<&'a dyn SendTo<C, SinkOf<L>>>,
    ) -> Self {
        Self {
            tx,
            #[cfg(wz_plans)]
            draft: None,
            own,
        }
    }

    /// Sends written into `draft`, the plan of the slot the operation holds; `tx` reaches the
    /// groups' rows.
    #[cfg(wz_plans)]
    pub(super) fn planned(tx: super::LinkTxOf<'a, C, L>, draft: super::plan::Draft<'a>) -> Self {
        Self {
            tx,
            draft: Some(draft),
            own: None,
        }
    }

    /// Tell the face at place `at`, whose link is `wire`, the operation's own message, the one
    /// its caller handed (`CoopEngine::planned_with`): whether it took it, `Some(true)` for a leg
    /// of the plan; `None` while the face holds no wire, the plan has no room for it, or the
    /// operation has no message of its own. `entry` keeps its entry for the next face.
    pub(super) fn own(
        &mut self,
        at: usize,
        wire: &super::FaceLink<C, L>,
        entry: &mut EntryAt,
    ) -> Option<bool> {
        #[cfg(wz_plans)]
        if let Some(draft) = self.draft.as_mut() {
            let index = (*entry.get_or_insert_with(|| draft.entry(None, |_| Some(Told::Own))))?;
            draft.leg(at, index);
            return Some(true);
        }
        let _ = entry;
        let own = self.own?;
        let took = super::send_through(wire, self.tx, own)?;
        own.told(at, took);
        Some(took)
    }

    /// What the caller holds: the groups' rows, and the faces whose sends are made now.
    #[cfg(any(
        feature = "group",
        all(wz_interest_answer, feature = "interest-answer", not(wz_round))
    ))]
    pub(super) fn tx(&self) -> super::LinkTxOf<'a, C, L> {
        self.tx
    }

    /// Whether the faces are sent to now, through what the caller holds, rather than by a plan's
    /// legs: what a send that is no leg of the plan (a face's settle) reads to reach the face by a
    /// try of its place instead.
    #[cfg(any(
        wz_plans,
        all(wz_interest_answer, feature = "interest-answer", not(wz_round))
    ))]
    pub(super) fn sends_now(&self) -> bool {
        #[cfg(wz_plans)]
        {
            self.draft.is_none()
        }
        #[cfg(not(wz_plans))]
        {
            true
        }
    }

    /// How many declarations a turn of a replay tells through these legs at most: a plan's room,
    /// less the Final that may end the turn; no bound for sends made now.
    fn turn_room(&self) -> usize {
        #[cfg(wz_plans)]
        if self.draft.is_some() {
            return super::plan::PLAN_ENTRIES - 1;
        }
        usize::MAX
    }

    /// Whether a message found the plan with no room left for it.
    fn is_short(&self) -> bool {
        #[cfg(wz_plans)]
        if let Some(draft) = &self.draft {
            return draft.is_short();
        }
        false
    }

    /// Tell the face at place `at`, whose link is `wire`, of `value`, the declaration `row`:
    /// whether it took it, `Some(true)` for a leg of the plan, whose refusal at its write is
    /// answered there; `None` while the face holds no wire, or the plan has no room for it.
    /// `entry` keeps the message's entry in the plan for the next face it is told to.
    fn tell(
        &mut self,
        at: usize,
        wire: &super::FaceLink<C, L>,
        row: Option<DeclaredRow>,
        value: Declared<'_>,
        entry: &mut EntryAt,
    ) -> Option<bool> {
        #[cfg(wz_plans)]
        if let Some(draft) = self.draft.as_mut() {
            if matches!(value, Declared::Unnamed) {
                return Some(false);
            }
            let index =
                (*entry.get_or_insert_with(|| draft.entry(row, |plan| told_of(plan, value))))?;
            draft.leg(at, index);
            return Some(true);
        }
        let _ = (at, row, entry);
        super::send_through(wire, self.tx, &|actions: &LinkActions<C, SinkOf<L>>| {
            tell_value(actions, value)
        })
    }

    /// Tell the face at place `at`, whose link is `wire`, of `retract`. A plan with no room for
    /// it tells it to no face: a retraction is told as it is made or not at all.
    fn retract(
        &mut self,
        at: usize,
        wire: &super::FaceLink<C, L>,
        retract: Retract<'_>,
        entry: &mut EntryAt,
    ) {
        #[cfg(wz_plans)]
        if let Some(draft) = self.draft.as_mut() {
            if let Some(index) =
                *entry.get_or_insert_with(|| draft.entry(None, |plan| gone_of(plan, retract)))
            {
                draft.leg(at, index);
            }
            return;
        }
        let _ = (at, entry);
        let _ = super::send_through(wire, self.tx, &|actions: &LinkActions<C, SinkOf<L>>| {
            retract.tell(actions);
            true
        });
    }

    /// Tell the face at place `at`, whose link is `wire`, the `DeclareFinal` of the initial
    /// interest, as an answer to an interest is written: `None` while the face holds no wire, or
    /// the plan has no room for it.
    #[cfg(any(wz_interest_answer, feature = "listen"))]
    fn initial_final(&mut self, at: usize, wire: &super::FaceLink<C, L>) -> Option<bool> {
        #[cfg(wz_plans)]
        if let Some(draft) = self.draft.as_mut() {
            let index = draft.entry(None, |_| Some(Told::InitialFinal))?;
            draft.leg(at, index);
            return Some(true);
        }
        let _ = at;
        super::send_through(wire, self.tx, &|actions: &LinkActions<C, SinkOf<L>>| {
            actions.send_declare_final_reply(INITIAL_INTEREST_ID);
            true
        })
    }
}

/// One message of a plan ([`super::plan::Entry`]): a declaration as [`Declared`] reads it, a
/// retraction as [`Retract`] does, or the Final of a replay, each with its texts copied into the
/// plan, so it borrows nothing of the session's state.
#[cfg(wz_plans)]
#[derive(Clone, Copy)]
pub(super) enum Told {
    /// A key expression declared as this mapping id.
    Keyexpr { id: ExprId, key: Span },
    /// A write filter's Interest.
    Interest {
        id: EntityId,
        kind: InterestKind,
        key: Span,
        mapping_id: ExprId,
        aggregate: bool,
        suffix: Option<Span>,
    },
    /// A subscriber, a queryable or a token, its key named by the shape the tables named it by.
    Entity {
        kind: DeclaredKind,
        id: EntityId,
        key: Span,
        shape: KeyShape,
        complete: bool,
        #[cfg(feature = "group")]
        origin: Locality,
    },
    /// A liveliness subscriber's Interest.
    #[cfg(feature = "liveliness")]
    Ask {
        id: EntityId,
        key: Span,
        mapping: ExprId,
        suffix: Span,
        history: bool,
    },
    /// A retraction.
    Gone(Gone),
    /// The `DeclareFinal` of the initial interest, after the last declaration of a replay.
    #[cfg(any(wz_interest_answer, feature = "listen"))]
    InitialFinal,
    /// The operation's own message, which its caller hands the plan's write and which borrows
    /// nothing of the session's state (a reply's parts, a keep-alive): written as the caller made
    /// it, its link's forms resolved at the write.
    Own,
}

/// A retraction of a plan ([`Told::Gone`]), as [`Retract`] reads it.
#[cfg(wz_plans)]
#[derive(Clone, Copy)]
pub(super) enum Gone {
    Keyexpr(ExprId),
    Interest(u64),
    Entity {
        kind: DeclaredKind,
        id: EntityId,
        names: Option<(ExprId, Span)>,
    },
}

/// `value` as a plan keeps it, its texts copied into `plan`: `None` for a declaration whose key
/// the tables name no more, or where the plan has no room for its texts.
#[cfg(wz_plans)]
fn told_of(plan: &mut Plan, value: Declared<'_>) -> Option<Told> {
    Some(match value {
        Declared::Keyexpr(id, key) => Told::Keyexpr {
            id,
            key: plan.copy(key)?,
        },
        Declared::Interest(interest) => {
            let key = plan.copy(interest.key)?;
            let suffix = match interest.suffix {
                Some(suffix) => Some(rest_of(plan, key, interest.key, suffix)?),
                None => None,
            };
            Told::Interest {
                id: interest.id,
                kind: interest.kind,
                key,
                mapping_id: interest.mapping_id,
                aggregate: interest.aggregate,
                suffix,
            }
        }
        Declared::Entity(entity) => Told::Entity {
            kind: entity.kind,
            id: entity.id,
            key: plan.copy(entity.key.text())?,
            shape: entity.key.shape(),
            complete: entity.complete,
            #[cfg(feature = "group")]
            origin: entity.origin,
        },
        #[cfg(feature = "liveliness")]
        Declared::Ask {
            id,
            key,
            form,
            history,
        } => {
            let copied = plan.copy(key)?;
            Told::Ask {
                id,
                key: copied,
                mapping: form.mapping,
                suffix: rest_of(plan, copied, key, form.suffix)?,
                history,
            }
        }
        Declared::Unnamed => return None,
    })
}

/// Where `rest` lies in `plan`, which copied `whole` at `span`: the tail of that copy where
/// `whole` ends with it, else a copy of its own.
#[cfg(wz_plans)]
fn rest_of(plan: &mut Plan, span: Span, whole: &str, rest: &str) -> Option<Span> {
    if whole.ends_with(rest) {
        span.tail(rest.len())
    } else {
        plan.copy(rest)
    }
}

/// `retract` as a plan keeps it, the rest of the key it names copied into `plan`.
#[cfg(wz_plans)]
fn gone_of(plan: &mut Plan, retract: Retract<'_>) -> Option<Told> {
    Some(Told::Gone(match retract {
        Retract::Keyexpr(id) => Gone::Keyexpr(id),
        Retract::Interest(id) => Gone::Interest(id),
        Retract::Entity { kind, id, names } => Gone::Entity {
            kind,
            id,
            names: match names {
                Some((mapping, rest)) => Some((mapping, plan.copy(rest)?)),
                None => None,
            },
        },
    }))
}

#[cfg(wz_plans)]
impl Told {
    /// The declaration it tells, read off `plan`, which copied it: `None` for a retraction and
    /// for the Final.
    pub(super) fn declared<'p>(&self, plan: &'p Plan) -> Option<Declared<'p>> {
        Some(match *self {
            Self::Keyexpr { id, key } => Declared::Keyexpr(id, plan.text(key)),
            Self::Interest {
                id,
                kind,
                key,
                mapping_id,
                aggregate,
                suffix,
            } => Declared::Interest(FilterInterest {
                id,
                kind,
                key: plan.text(key),
                mapping_id,
                aggregate,
                suffix: suffix.map(|suffix| plan.text(suffix)),
            }),
            Self::Entity {
                kind,
                id,
                key,
                shape,
                complete,
                #[cfg(feature = "group")]
                origin,
            } => match shape.name(plan.text(key)) {
                Some(key) => Declared::Entity(ToldEntity {
                    kind,
                    id,
                    key,
                    complete,
                    #[cfg(feature = "group")]
                    origin,
                }),
                None => Declared::Unnamed,
            },
            #[cfg(feature = "liveliness")]
            Self::Ask {
                id,
                key,
                mapping,
                suffix,
                history,
            } => Declared::Ask {
                id,
                key: plan.text(key),
                form: WireForm {
                    mapping,
                    suffix: plan.text(suffix),
                },
                history,
            },
            Self::Gone(_) | Self::Own => return None,
            #[cfg(any(wz_interest_answer, feature = "listen"))]
            Self::InitialFinal => return None,
        })
    }

    /// Whether it is a declaration, which a refusal at its write leaves to the face's replay:
    /// a retraction is told as it is made or not at all, and the Final is owed again by its replay.
    pub(super) fn is_declaration(&self) -> bool {
        !matches!(self, Self::Gone(_) | Self::Own) && !self.is_final()
    }

    /// Whether it is the operation's own message (`Legs::own`), whose outcome on each face the
    /// operation is told (`SendTo::told`).
    #[cfg(wz_plans)]
    pub(super) fn is_own(&self) -> bool {
        matches!(self, Self::Own)
    }

    /// Whether it is the Final of a replay.
    pub(super) fn is_final(&self) -> bool {
        #[cfg(any(wz_interest_answer, feature = "listen"))]
        {
            matches!(self, Self::InitialFinal)
        }
        #[cfg(not(any(wz_interest_answer, feature = "listen")))]
        {
            false
        }
    }

    /// Write it to the link whose actions are `actions`, its texts read off `plan`, the
    /// operation's own message by `own`: whether the link took it. A retraction and the Final
    /// count as taken, as a send of them does where it is made now.
    pub(super) fn tell_link<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        plan: &Plan,
        actions: &LinkActions<C, D>,
        own: Option<&dyn SendTo<C, D>>,
    ) -> bool {
        match *self {
            Self::Own => own.is_none_or(|own| own.send_to(actions)),
            Self::Gone(gone) => {
                let retract = match gone {
                    Gone::Keyexpr(id) => Retract::Keyexpr(id),
                    Gone::Interest(id) => Retract::Interest(id),
                    Gone::Entity { kind, id, names } => Retract::Entity {
                        kind,
                        id,
                        names: names.map(|(mapping, rest)| (mapping, plan.text(rest))),
                    },
                };
                retract.tell(actions);
                true
            }
            #[cfg(any(wz_interest_answer, feature = "listen"))]
            Self::InitialFinal => {
                actions.send_declare_final_reply(INITIAL_INTEREST_ID);
                true
            }
            _ => self
                .declared(plan)
                .is_some_and(|value| tell_value(actions, value)),
        }
    }
}

/// Whether the replay of `face` is past the declaration at `place`, so its link is told it now:
/// in a build that reaches no pace, once the lap its link came up with ran. A face the
/// declaration's links (`links`) do not admit is told nothing of it, now or in its replay. The
/// cursor is read as a declaration inserted at `place` would move it, which for one standing
/// there is whether the replay already passed it.
fn emits_now<C: ClockSource + 'static, L: CoopLinks + 'static>(
    face: &Face<C, L>,
    row: &super::registry::RowHold,
    place: usize,
    links: RowLinks,
) -> bool {
    if !links.admits(link_sets::face_link(row)) {
        return false;
    }
    if !ReplayPacing::REACHABLE {
        return !face.replay.lap_owed;
    }
    let mut cursor = face.replay.cursor;
    cursor.inserted(place) == Insertion::EmitNow
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each table of entities names the kind its rows are told and retracted as, through the
    /// session's one send of an entity's declaration and retraction, and a table whose rows are
    /// key expressions or Interests names none; a retraction carries the kind, the id and the key
    /// it names, and a liveliness subscriber's is its Interest's Final. The CONTROL is the
    /// subscribers' table, which every build keeps. Turned red by an arm of `entity_kind` that
    /// names another kind or names one for a table of no entities, and by `retraction_of`
    /// dropping the kind or the names.
    #[test]
    fn each_table_of_entities_is_told_and_retracted_by_its_kind_alone() {
        assert_eq!(
            entity_kind(DeclaredTable::Subscribers),
            Some(DeclaredKind::Subscriber),
            "CONTROL: a subscriber's row is told as a subscriber"
        );
        #[cfg(feature = "queryable")]
        assert_eq!(
            entity_kind(DeclaredTable::Queryables),
            Some(DeclaredKind::Queryable)
        );
        #[cfg(not(feature = "queryable"))]
        assert_eq!(entity_kind(DeclaredTable::Queryables), None);
        #[cfg(feature = "liveliness")]
        assert_eq!(
            entity_kind(DeclaredTable::Tokens),
            Some(DeclaredKind::Token)
        );
        #[cfg(not(feature = "liveliness"))]
        assert_eq!(entity_kind(DeclaredTable::Tokens), None);
        for table in [
            DeclaredTable::Keyexprs,
            DeclaredTable::Interests,
            DeclaredTable::LivelinessSubscribers,
        ] {
            assert_eq!(
                entity_kind(table),
                None,
                "{table:?} holds no entity told by kind"
            );
        }
        assert!(matches!(
            super::super::retraction_of(DeclaredTable::Subscribers, 7, Some((3, "x"))),
            Some(Retract::Entity {
                kind: DeclaredKind::Subscriber,
                id: 7,
                names: Some((3, "x")),
            })
        ));
        assert!(matches!(
            super::super::retraction_of(DeclaredTable::LivelinessSubscribers, 9, None),
            Some(Retract::Interest(9))
        ));
        assert!(super::super::retraction_of(DeclaredTable::Keyexprs, 1, None).is_none());
    }

    /// A session's tables of the region policy, their rows and their key arena, laid out as a
    /// region of the build's shape lays them out: tables made rowless hold no row to declare in.
    #[cfg(not(wz_on_use))]
    struct OneTables {
        tables: super::super::CoopTables,
        rows: wz_session_core::session_tables::SessionRows<super::super::CoopRows>,
        keys: wz_session_core::key_arena::KeyArena<4096>,
    }

    /// Run `test` on tables placed over a zeroed `OneTables` by their description, dropped in
    /// place and given back after.
    #[cfg(not(wz_on_use))]
    fn with_placed_tables(test: impl FnOnce(&mut super::super::CoopTables)) {
        use alloc::alloc::{alloc_zeroed, dealloc, Layout};
        use core::ptr::{addr_of_mut, NonNull};
        use wz_session_core::bounded::RegionLines;
        use wz_session_core::session_tables::SESSION_TABLE_LINES;

        const LINES: RegionLines<SESSION_TABLE_LINES> = super::super::CoopTables::places(
            core::mem::offset_of!(OneTables, tables),
            core::mem::offset_of!(OneTables, rows),
        );
        let layout = Layout::new::<OneTables>();
        // SAFETY: the layout is of a type of some bytes.
        let block = unsafe { alloc_zeroed(layout) };
        let region = NonNull::new(block).expect("the test allocator answers");
        let at = block.cast::<OneTables>();
        // SAFETY: the zeroed block is a `OneTables`, each field of which is empty at zero bytes;
        // the key arena is reached by this one reference, made before any key exists and not used
        // after `space`, and stays in the block until it is given back below.
        let keys = unsafe {
            (*addr_of_mut!((*at).keys))
                .space(wz_session_core::limits::SessionLimits::defaults().max_keyexpr_bytes_held())
        };
        // SAFETY: the description is the block's own, its lines naming the tables' columns and
        // handle in it and the rows beside them, which nothing else reaches.
        unsafe { wz_session_core::key_arena::place_region(region, keys, &LINES) };
        // SAFETY: the tables field alone; the rows and the key arena are reached only through the
        // tables from here on.
        test(unsafe { &mut *addr_of_mut!((*at).tables) });
        // SAFETY: the tables are dropped once, in place, while the key arena their keys lie in is
        // still in the block; then the block goes back with its layout.
        unsafe {
            core::ptr::drop_in_place(addr_of_mut!((*at).tables));
            dealloc(block, layout);
        }
    }

    /// Does nothing with what it is handed: the callback of a row whose calls this module never
    /// makes.
    #[cfg(not(wz_on_use))]
    unsafe fn hears_nothing(
        _context: *mut core::ffi::c_void,
        _sample: &wz_session_core::sink::SampleRef<'_>,
    ) {
    }

    /// A subscriber's row is read into the one declaration value every link's send writes, under
    /// the id and kind its table names; the same handle named as a row of another table reads as
    /// none, and so does the row once it is undeclared. The CONTROL is the subscriber read while
    /// it stands. Turned red by an arm of `declared_value` that reads another table's row, drops
    /// the row's id or kind, or reads a row the tables hold no more.
    #[cfg(not(wz_on_use))]
    #[test]
    fn a_row_is_read_into_its_declaration_by_its_own_table_alone() {
        use wz_capi_port::{SubscriberSink, WireKey};
        use wz_session_core::locality::Locality;
        use wz_session_core::session_tables::KeyForm;

        with_placed_tables(|tables| {
            // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
            let sink = unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
            let declared = tables
                .declare_subscriber(
                    "demo/a",
                    Locality::Any,
                    KeyForm::default(),
                    super::super::SubscriberRow::new(WireKey::literal().into_anchor(), sink, false),
                )
                .map_err(|refused| refused.why)
                .expect("the subscriber is declared");
            let row = DeclaredRow::of(declared.handle);
            match declared_value(tables, row) {
                Some(Declared::Entity(ToldEntity {
                    kind: DeclaredKind::Subscriber,
                    id,
                    complete: false,
                    ..
                })) => assert_eq!(id, declared.id, "the row's own id is told"),
                _ => panic!("CONTROL: a subscriber's row is read as a subscriber's declaration"),
            }
            let elsewhere = DeclaredRow {
                table: DeclaredTable::Keyexprs,
                row: row.row,
            };
            assert!(
                declared_value(tables, elsewhere).is_none(),
                "a handle named as another table's row reads that table, which holds none"
            );
            let undeclared = tables.undeclare_subscriber(declared.handle);
            assert!(undeclared.is_some(), "the subscriber stood");
            drop(undeclared);
            assert!(
                declared_value(tables, row).is_none(),
                "a row the tables hold no more names no declaration"
            );
        });
    }

    /// Hears nothing of a token it is handed: the callback of a liveliness subscriber whose calls
    /// this module never makes.
    #[cfg(all(feature = "liveliness", not(wz_on_use)))]
    unsafe fn hears_no_token(
        _context: *mut core::ffi::c_void,
        _sample: wz_session_core::declare::liveliness_sample::LivelinessSample<'_>,
    ) {
    }

    /// A liveliness subscriber's row is a row of the subscribers' one table: read through a word
    /// of either table it is its Interest, with its history, and the replay's order walks it once,
    /// at its rank among the subscribers' slots, with no lap of its own. The CONTROL is the
    /// subscriber declared before it, at the first place. Turned red by `declared_value` reading
    /// the row as a subscriber's declaration, by `ORDER` walking the table's slots twice, or by a
    /// place of the liveliness subscriber outside the subscribers' lap (`lap_of`).
    #[cfg(all(feature = "liveliness", not(wz_on_use)))]
    #[test]
    fn a_liveliness_subscribers_row_is_told_as_its_interest_in_the_subscribers_lap() {
        use wz_capi_port::{LivelinessSink, SubscriberSink, WireKey};
        use wz_session_core::locality::Locality;
        use wz_session_core::session_tables::KeyForm;

        with_placed_tables(|tables| {
            // SAFETY: `hears_nothing` reads nothing, and no context or drop is given.
            let sink = unsafe { SubscriberSink::raw(hears_nothing, core::ptr::null_mut(), None) };
            let subscriber = tables
                .declare_subscriber(
                    "demo/a",
                    Locality::Any,
                    KeyForm::default(),
                    super::super::SubscriberRow::new(WireKey::literal().into_anchor(), sink, false),
                )
                .map_err(|refused| refused.why)
                .expect("the subscriber is declared");
            // SAFETY: `hears_no_token` reads nothing, and no context or drop is given.
            let sink = unsafe { LivelinessSink::raw(hears_no_token, core::ptr::null_mut(), None) };
            let live = tables
                .declare_liveliness_subscriber(
                    "demo/l",
                    true,
                    KeyForm::default(),
                    super::super::LivelinessRow::new(WireKey::literal().into_anchor(), sink),
                )
                .map_err(|refused| refused.why)
                .expect("the liveliness subscriber is declared");
            let bits = DeclaredRow::of(live.handle).row;
            for table in [
                DeclaredTable::LivelinessSubscribers,
                DeclaredTable::Subscribers,
            ] {
                match declared_value(tables, DeclaredRow { table, row: bits }) {
                    Some(Declared::Ask { id, history, .. }) => {
                        assert_eq!(id, live.id, "the row's own id is told");
                        assert!(history, "with the history it asked for");
                    }
                    _ => panic!("a liveliness subscriber's row is told as its Interest"),
                }
            }
            assert_eq!(
                declared_at(tables, 0),
                Some(DeclaredRow::of(subscriber.handle)),
                "CONTROL: the subscriber holds the first place"
            );
            assert_eq!(
                declared_at(tables, 1),
                Some(DeclaredRow {
                    table: DeclaredTable::Subscribers,
                    row: bits,
                }),
                "the liveliness subscriber is the next row of the same lap"
            );
            assert_eq!(
                held_before(tables, None),
                2,
                "each row holds one place: no table's slots are walked twice"
            );
            assert_eq!(
                held_before(tables, Some(lap_of(DeclaredTable::LivelinessSubscribers))),
                0,
                "a liveliness subscriber's place is counted from the subscribers' lap"
            );
        });
    }

    /// The cursor a turn of `burst` leaves when the link refuses its first send.
    fn refused_at_once(replay: &Replay, burst: usize) -> ReplayCursor {
        let mut cursor = replay.cursor;
        let places = cursor.turn(burst);
        cursor.refused(places.start);
        cursor
    }

    /// A pace of two a turn every 10 ms that answers a refused turn by waiting `retry_ms` and
    /// gives up after `bound_ms` with nothing told: values inside a host build's domains of the
    /// two retry limits.
    fn pace_answering(retry_ms: usize, bound_ms: usize) -> Option<ReplayPacing> {
        ReplayPacing::new(2, 10).map(|pace| {
            pace.with_refusal(retry_ms, bound_ms)
                .expect("a host build's domains hold every retry value")
        })
    }

    /// With no retry wait, the retry limit's default, a refused turn gives the replay up and the
    /// link with it, as the tokio host's does: it is not tried again at the turn interval, and
    /// nothing more is owed over that link.
    #[test]
    fn a_refused_turn_ends_the_link_when_the_pace_retries_nothing() {
        // A build that reaches no pace has no turn to time (`Replay::next_turn_ms`).
        if !ReplayPacing::REACHABLE {
            return;
        }
        let pace = pace_answering(0, 0);
        let mut replay = Replay::idle();
        replay.begin(5, 100);
        let cursor = refused_at_once(&replay, 2);
        assert_eq!(
            replay.settle(cursor, false, true, 100, pace),
            TurnEnd::EndsLink
        );
        assert!(replay.finished(), "the link that ends is owed nothing more");
        assert_eq!(replay.next_turn_ms(), None);
    }

    /// With a retry wait, a refused turn is tried again after that wait and not the turn
    /// interval, until no declaration has gone out for the no-progress bound, counted from the
    /// start of the replay when none has.
    #[test]
    fn a_refused_turn_is_retried_at_the_retry_wait_until_no_progress_ends_the_link() {
        // A build that reaches no pace has no turn to time (`Replay::next_turn_ms`).
        if !ReplayPacing::REACHABLE {
            return;
        }
        let pace = pace_answering(3, 50);
        let mut replay = Replay::idle();
        replay.begin(5, 100);
        let cursor = refused_at_once(&replay, 2);
        assert_eq!(replay.settle(cursor, false, true, 120, pace), TurnEnd::Kept);
        assert_eq!(
            replay.next_turn_ms(),
            Some(123),
            "the retry wait (3 ms), not the turn interval (10 ms)"
        );
        let cursor = refused_at_once(&replay, 2);
        assert_eq!(replay.settle(cursor, false, true, 149, pace), TurnEnd::Kept);
        let cursor = refused_at_once(&replay, 2);
        assert_eq!(
            replay.settle(cursor, false, true, 150, pace),
            TurnEnd::EndsLink,
            "50 ms with nothing told since the replay began"
        );
        assert!(replay.finished());
    }

    /// A declaration the link took starts the no-progress stretch again, even in a turn the link
    /// then cut short; and a no-progress bound of 0 never gives up.
    #[test]
    fn a_declaration_told_starts_the_no_progress_stretch_again() {
        // A build that reaches no pace has no turn to time (`Replay::next_turn_ms`).
        if !ReplayPacing::REACHABLE {
            return;
        }
        let pace = pace_answering(3, 50);
        let mut replay = Replay::idle();
        replay.begin(5, 100);
        let mut cursor = replay.cursor;
        let places = cursor.turn(2);
        cursor.refused(places.start + 1);
        assert_eq!(replay.settle(cursor, true, true, 140, pace), TurnEnd::Kept);
        let cursor = refused_at_once(&replay, 2);
        assert_eq!(replay.settle(cursor, false, true, 189, pace), TurnEnd::Kept);
        let cursor = refused_at_once(&replay, 2);
        assert_eq!(
            replay.settle(cursor, false, true, 190, pace),
            TurnEnd::EndsLink
        );

        let patient = pace_answering(3, 0);
        let mut replay = Replay::idle();
        replay.begin(5, 0);
        let cursor = refused_at_once(&replay, 2);
        assert_eq!(
            replay.settle(cursor, false, true, u64::MAX, patient),
            TurnEnd::Kept
        );
    }

    /// A peer is told the places its replay's cursor is past, and all of them once it is finished;
    /// a refused turn holds back what is owed until a turn is taken. Turned red by a place counted
    /// told before its turn (`Replay::has_told`), or a refusal still held after a turn the link
    /// took (`Replay::settle`).
    #[cfg(all(feature = "link-sets", feature = "liveliness"))]
    #[test]
    fn a_place_is_told_once_the_cursor_is_past_it_and_a_refusal_holds_the_rest_back() {
        // A build that reaches no pace tells the whole sequence in one lap.
        if !ReplayPacing::REACHABLE {
            return;
        }
        let pace = pace_answering(3, 0);
        let mut replay = Replay::idle();
        assert!(replay.has_told(0), "an idle replay owes nothing");
        replay.begin(4, 0);
        assert!(!replay.has_told(0), "nothing is told before the first turn");
        let mut cursor = replay.cursor;
        let _ = cursor.turn(2);
        assert_eq!(replay.settle(cursor, true, false, 0, pace), TurnEnd::Kept);
        assert!(replay.has_told(1) && !replay.has_told(2));
        assert!(!replay.held_back());
        let cursor = refused_at_once(&replay, 2);
        assert_eq!(replay.settle(cursor, false, true, 10, pace), TurnEnd::Kept);
        assert!(replay.held_back(), "the refused turn holds the rest back");
        assert!(!replay.has_told(2), "the refused place is still owed");
        let mut cursor = replay.cursor;
        let _ = cursor.turn(usize::MAX);
        assert_eq!(replay.settle(cursor, true, false, 20, pace), TurnEnd::Kept);
        assert!(replay.has_told(3) && !replay.held_back());
        replay.discard();
        assert!(!replay.held_back());
    }

    /// A turn the link took whole waits the interval when more is owed and nothing when all is
    /// told.
    #[test]
    fn a_turn_not_refused_waits_the_interval_until_all_is_told() {
        // A build that reaches no pace has no turn to time (`Replay::next_turn_ms`).
        if !ReplayPacing::REACHABLE {
            return;
        }
        let pace = ReplayPacing::new(2, 10);
        let mut paced = Replay::idle();
        paced.begin(5, 100);
        let mut cursor = paced.cursor;
        let _ = cursor.turn(2);
        assert_eq!(paced.settle(cursor, true, false, 100, pace), TurnEnd::Kept);
        assert_eq!(paced.next_turn_ms(), Some(110));
        let mut cursor = paced.cursor;
        let _ = cursor.turn(usize::MAX);
        assert_eq!(paced.settle(cursor, true, false, 110, pace), TurnEnd::Kept);
        assert!(paced.finished());
    }

    /// The Final of the initial interest is taken by the turn that finishes the replay and by no
    /// other: not while a declaration is still owed, once when none is, and not again by a replay
    /// begun anew over the same link. Turned red by a Final taken before the last turn, or twice.
    #[cfg(any(wz_interest_answer, feature = "listen"))]
    #[test]
    fn the_initial_final_is_taken_once_by_the_turn_that_finishes_the_replay() {
        let mut replay = Replay::idle();
        replay.owe_initial_final(true);
        replay.begin(3, 0);
        // A build that reaches no pace tells the whole sequence in the lap its link comes up with.
        if ReplayPacing::REACHABLE {
            let pace = ReplayPacing::new(2, 10);
            let mut cursor = replay.cursor;
            let _ = cursor.turn(2);
            assert_eq!(replay.settle(cursor, true, false, 0, pace), TurnEnd::Kept);
            assert!(
                !replay.take_initial_final(TurnEnd::Kept),
                "one declaration is still owed"
            );
            let mut cursor = replay.cursor;
            let _ = cursor.turn(2);
            assert_eq!(replay.settle(cursor, true, false, 10, pace), TurnEnd::Kept);
        }
        assert!(
            replay.take_initial_final(TurnEnd::Kept),
            "the turn that tells the last declaration takes it"
        );
        assert!(!replay.take_initial_final(TurnEnd::Kept), "and only once");
        replay.begin(0, 20);
        assert!(
            !replay.take_initial_final(TurnEnd::Kept),
            "a redeclaration over the same link owes no second Final"
        );
    }

    /// A turn that ends the link drops the owed Final, as a link that goes does: the next link is
    /// owed its own, from its own coming up. The CONTROL is a link that comes up owing none, which
    /// is sent none, beside one that owes it. Turned red by a Final sent over a link whose replay
    /// was given up on, or carried to the next link.
    #[cfg(any(wz_interest_answer, feature = "listen"))]
    #[test]
    fn a_link_that_ends_drops_the_owed_initial_final() {
        let mut replay = Replay::idle();
        replay.owe_initial_final(true);
        replay.begin(0, 0);
        assert!(!replay.take_initial_final(TurnEnd::EndsLink));
        assert!(
            !replay.take_initial_final(TurnEnd::Kept),
            "given up with the link"
        );

        replay.owe_initial_final(true);
        replay.discard();
        assert!(
            !replay.take_initial_final(TurnEnd::Kept),
            "gone with the link"
        );

        replay.owe_initial_final(false);
        replay.begin(0, 0);
        assert!(!replay.take_initial_final(TurnEnd::Kept), "none was owed");
        replay.owe_initial_final(true);
        assert!(replay.take_initial_final(TurnEnd::Kept), "one was owed");
    }

    /// A turn is due only while the replay owes one and its time has come: never for a replay
    /// that owes nothing, before its interval, or once it is finished.
    #[test]
    fn a_turn_is_due_only_while_owed_and_at_its_time() {
        let mut replay = Replay::idle();
        assert!(!replay.turn_due(u64::MAX), "an idle replay owes no turn");
        // A build that reaches no pace has no turn to time (`Replay::next_turn_ms`).
        if !ReplayPacing::REACHABLE {
            replay.begin(3, 100);
            assert!(!replay.turn_due(u64::MAX));
            return;
        }
        let pace = ReplayPacing::new(2, 10);
        replay.begin(5, 100);
        assert!(!replay.turn_due(99));
        assert!(replay.turn_due(100), "the first turn is due at once");
        let mut cursor = replay.cursor;
        let _ = cursor.turn(2);
        assert_eq!(replay.settle(cursor, true, false, 100, pace), TurnEnd::Kept);
        assert!(!replay.turn_due(109), "the next turn waits the interval");
        assert!(replay.turn_due(110));
        let mut cursor = replay.cursor;
        let _ = cursor.turn(usize::MAX);
        assert_eq!(replay.settle(cursor, true, false, 110, pace), TurnEnd::Kept);
        assert!(!replay.turn_due(u64::MAX), "a finished replay owes no turn");
    }

    /// A session that is not paced gives its replay up on the first send the link refuses, even
    /// after the link took some of the turn, so the link ends and the next one is told everything
    /// from the start, as upstream's reopen does; it does not try the send again on this link.
    #[test]
    fn an_unpaced_refusal_ends_the_link() {
        let mut unpaced = Replay::idle();
        unpaced.begin(3, 100);
        let mut cursor = unpaced.cursor;
        let places = cursor.turn(usize::MAX);
        cursor.refused(places.start + 1);
        assert_eq!(
            unpaced.settle(cursor, true, true, 100, None),
            TurnEnd::EndsLink
        );
        assert!(
            unpaced.finished(),
            "the link that ends is owed nothing more"
        );
        assert_eq!(unpaced.next_turn_ms(), None);

        // Control: the same session with nothing refused tells everything and keeps its link.
        let mut whole = Replay::idle();
        whole.begin(3, 100);
        let mut cursor = whole.cursor;
        let _ = cursor.turn(usize::MAX);
        assert_eq!(whole.settle(cursor, true, false, 100, None), TurnEnd::Kept);
        assert!(whole.finished());
    }
}
